//! Buffered and direct gzip output adapted from gzwrite.c.
use super::*;
use crate::deflate::{deflate, deflateEnd, deflateInit2_, deflateParams, deflateReset};

impl File {
    fn init_write(&mut self) -> bool {
        if self.size != 0 {
            return true;
        }
        // SAFETY: gzbuffer bounds want to allow doubling. The embedded
        // stream has a stable address and default allocation callbacks.
        // Publish the two buffers only after successful initialization.
        unsafe {
            let input = libc::malloc(self.want as usize * 2).cast::<u8>();
            if input.is_null() {
                self.error(MEM_ERROR, c"");
                return false;
            }
            if self.direct == 0 {
                let output = libc::malloc(self.want as usize).cast::<u8>();
                if output.is_null()
                    || deflateInit2_(
                        &raw mut self.stream,
                        self.level,
                        8,
                        31,
                        8,
                        self.strategy,
                        crate::zlibVersion(),
                        size_of::<Stream>() as c_int,
                    ) != OK
                {
                    libc::free(output.cast());
                    libc::free(input.cast());
                    self.error(MEM_ERROR, c"");
                    return false;
                }
                self.output = output;
                self.x.next = output;
                self.stream.next_out = output;
                self.stream.avail_out = self.want;
            }
            self.input = input;
            self.size = self.want;
        }
        true
    }

    // SAFETY: src covers the indicated initialized bytes for this call.
    unsafe fn send(&mut self, src: *const u8, count: usize) -> Option<u32> {
        self.again = 0;
        // SAFETY: Limit each syscall to 1 GiB as in gz_comp, fitting
        // both POSIX ssize_t and Windows int. errno is thread-local.
        let n = unsafe {
            *errno_slot() = 0;
            libc::write(self.fd, src.cast(), count.min(1 << 30) as _)
        };
        if n < 0 {
            self.io_error();
            None
        } else {
            Some(n as u32)
        }
    }

    fn pump(&mut self, flush: i32) -> bool {
        if !self.init_write() {
            return false;
        }
        // SAFETY: Pending input is either within the handle's own buffer
        // or temporarily borrowed during write_data. The output cursors
        // delimit produced bytes in the separate allocation. Reset and
        // compression use the same embedded stream throughout its lifetime.
        unsafe {
            if self.direct != 0 {
                while self.stream.avail_in != 0 {
                    let Some(n) = self.send(self.stream.next_in, self.stream.avail_in as usize)
                    else {
                        return false;
                    };
                    self.stream.avail_in -= n;
                    self.stream.next_in = self.stream.next_in.add(n as usize);
                }
                return true;
            }
            if self.reset != 0 {
                if self.stream.avail_in == 0 && flush == 0 {
                    return true;
                }
                deflateReset(&raw mut self.stream);
                self.reset = 0;
            }
            let mut rc = OK;
            loop {
                if self.stream.avail_out == 0 || (flush != 0 && (flush != 4 || rc == 1)) {
                    while self.stream.next_out > self.x.next {
                        let count = self.stream.next_out.addr() - self.x.next.addr();
                        let Some(n) = self.send(self.x.next, count) else {
                            return false;
                        };
                        self.x.next = self.x.next.add(n as usize);
                    }
                    if self.stream.avail_out == 0 {
                        self.stream.avail_out = self.size;
                        self.stream.next_out = self.output;
                        self.x.next = self.output;
                    }
                }
                let before = self.stream.avail_out;
                rc = deflate(&raw mut self.stream, flush);
                if rc == STREAM_ERROR {
                    self.error(STREAM_ERROR, c"internal error: deflate stream corrupt");
                    return false;
                }
                if self.stream.avail_out == before {
                    break;
                }
            }
        }
        if flush == 4 {
            self.reset = 1;
        }
        true
    }

    fn zero(&mut self) -> bool {
        if self.skip == 0 {
            return true;
        }
        if (self.stream.avail_in != 0 && !self.pump(0)) || !self.init_write() {
            return false;
        }
        // SAFETY: The first chunk is the largest. All subsequent chunks
        // reuse the same initialized prefix of the private input buffer.
        unsafe {
            self.input
                .write_bytes(0, self.skip.min(self.size.into()) as usize);
        }
        while self.skip > 0 {
            let n = self.skip.min(self.size.into()) as u32;
            self.stream.next_in = self.input;
            self.stream.avail_in = n;
            let ok = self.pump(0);
            let used = i64::from(n - self.stream.avail_in);
            self.x.pos = self.x.pos.wrapping_add(used);
            self.skip -= used;
            if !ok {
                return false;
            }
        }
        true
    }

    pub(super) fn finish(&mut self) -> i32 {
        let mut rc = if self.zero() { OK } else { self.err };
        if !self.pump(4) {
            rc = self.err;
        }
        if self.size != 0 && self.direct == 0 {
            // SAFETY: A non-direct initialized writer owns one encoder.
            unsafe {
                deflateEnd(&raw mut self.stream);
            }
        }
        rc
    }
}

fn writer(file: Option<&mut File>) -> Option<&mut File> {
    let f = file?;
    if f.mode != WRITE || (f.err != OK && f.again == 0) {
        return None;
    }
    f.clear();
    Some(f)
}

impl File {
    // SAFETY: The source is readable for len bytes, separate from the
    // handle and its allocations. A zero length permits a null pointer.
    unsafe fn write_data(&mut self, mut src: *const u8, len: usize) -> usize {
        if len == 0 || !self.init_write() || !self.zero() {
            return 0;
        }
        let mut left = len;
        if len < self.size as usize {
            while left != 0 {
                if self.stream.avail_in == 0 {
                    self.stream.next_in = self.input;
                }
                let have =
                    self.stream.next_in.addr() - self.input.addr() + self.stream.avail_in as usize;
                let n = left.min((self.size as usize).saturating_sub(have));
                if n != 0 {
                    // SAFETY: Only copy within the first half of the input
                    // buffer. Remaining source bytes are live until return.
                    unsafe {
                        ptr::copy_nonoverlapping(src, self.input.add(have), n);
                        src = src.add(n);
                    }
                    self.stream.avail_in += n as u32;
                    self.x.pos = self.x.pos.wrapping_add(n as i64);
                    left -= n;
                }
                if left != 0 && !self.pump(0) {
                    return if self.again != 0 { len - left } else { 0 };
                }
            }
        } else {
            if self.stream.avail_in != 0 && !self.pump(0) {
                return 0;
            }
            self.stream.next_in = src;
            while left != 0 {
                let chunk = left.min(u32::MAX as usize) as u32;
                self.stream.avail_in = chunk;
                let ok = self.pump(0);
                let n = chunk - self.stream.avail_in;
                self.x.pos = self.x.pos.wrapping_add(n.into());
                left -= n as usize;
                if !ok {
                    // A later flush retries unconsumed input. Snapshot it
                    // before returning ownership of the caller's buffer.
                    let pending = self.stream.avail_in as usize;
                    // SAFETY: The caller still lends pending bytes starting
                    // at next_in. All prior buffered input was drained, so
                    // realloc can move our private buffer without losing
                    // any live cursors. A failed realloc leaves input valid.
                    unsafe {
                        if pending > 2 * self.size as usize {
                            let grown = libc::realloc(self.input.cast(), pending).cast::<u8>();
                            if grown.is_null() {
                                self.stream.avail_in = 0;
                                self.stream.next_in = ptr::null();
                                self.again = 0;
                                self.error(MEM_ERROR, c"");
                                return 0;
                            }
                            self.input = grown;
                        }
                        ptr::copy_nonoverlapping(self.stream.next_in, self.input, pending);
                    }
                    self.stream.next_in = self.input;
                    return if self.again != 0 { len - left } else { 0 };
                }
            }
            self.stream.next_in = ptr::null();
        }
        len
    }
}

// SAFETY: Unique zlib.h symbol. For valid lengths the caller lends a
// readable source separate from the file for the duration of the call.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzwrite(
    file: Option<&mut File>,
    buf: *const core::ffi::c_void,
    len: c_uint,
) -> c_int {
    let Some(f) = writer(file) else {
        return 0;
    };
    if len > i32::MAX as u32 {
        f.error(DATA_ERROR, c"requested length does not fit in int");
        return 0;
    }
    // SAFETY: Forward the caller's source and checked count.
    unsafe { f.write_data(buf.cast(), len as usize) as i32 }
}

// SAFETY: Unique zlib.h symbol. For a representable length the caller
// supplies the indicated readable items outside the handle.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzfwrite(
    buf: *const core::ffi::c_void,
    size: usize,
    count: usize,
    file: Option<&mut File>,
) -> usize {
    let Some(f) = writer(file) else {
        return 0;
    };
    let Some(len) = size.checked_mul(count) else {
        f.error(STREAM_ERROR, c"request does not fit in a size_t");
        return 0;
    };
    if len == 0 {
        return 0;
    }
    // SAFETY: The product fits and is covered by the source contract.
    unsafe { f.write_data(buf.cast(), len) / size }
}

// SAFETY: Unique zlib.h symbol. The handle is exclusively lent or null.
#[unsafe(no_mangle)]
extern "C" fn gzputc(file: Option<&mut File>, ch: c_int) -> c_int {
    let Some(f) = writer(file) else {
        return -1;
    };
    let byte = ch as u8;
    // SAFETY: The local byte lives through the synchronous write.
    if unsafe { f.write_data(&byte, 1) } == 1 {
        byte.into()
    } else {
        -1
    }
}

// SAFETY: Unique zlib.h symbol. A writable handle receives a readable,
// terminated string outside the handle's allocations.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzputs(file: Option<&mut File>, s: *const c_char) -> c_int {
    let Some(f) = writer(file) else {
        return -1;
    };
    // SAFETY: The provided string is readable through the terminator.
    let len = unsafe { CStr::from_ptr(s) }.to_bytes().len();
    if len > i32::MAX as usize {
        f.error(STREAM_ERROR, c"string length does not fit in int");
        return -1;
    }
    // SAFETY: The source contains len bytes before the terminator.
    let n = unsafe { f.write_data(s.cast(), len) };
    if n == 0 && len != 0 { -1 } else { n as i32 }
}

// SAFETY: Unique zlib.h export. The handle is exclusively lent or null.
#[unsafe(no_mangle)]
extern "C" fn gzflush(file: Option<&mut File>, flush: c_int) -> c_int {
    let Some(f) = writer(file) else {
        return STREAM_ERROR;
    };
    if !(0..=4).contains(&flush) {
        return STREAM_ERROR;
    }
    if f.zero() {
        f.pump(flush);
    }
    f.err
}

// SAFETY: Unique zlib.h export. The handle is exclusively lent or null.
#[unsafe(no_mangle)]
extern "C" fn gzsetparams(file: Option<&mut File>, level: c_int, strategy: c_int) -> c_int {
    let Some(f) = writer(file.filter(|f| f.direct == 0)) else {
        return STREAM_ERROR;
    };
    if level == f.level && strategy == f.strategy {
        return OK;
    }
    if !f.zero() {
        return f.err;
    }
    if f.size != 0 {
        if f.stream.avail_in != 0 && !f.pump(5) {
            return f.err;
        }
        // SAFETY: Only gzip writers with a live initialized encoder reach
        // this point. Both cursors refer to storage owned by this handle.
        unsafe {
            deflateParams(&raw mut f.stream, level, strategy);
        }
    }
    f.level = level;
    f.strategy = strategy;
    OK
}

#[cfg(all(test, target_os = "linux"))]
mod tests;

impl File {
    // Keep the second half free for one bounded vsnprintf call.
    fn vacate(&mut self) -> bool {
        if self.stream.avail_in == 0 {
            self.stream.next_in = self.input;
            return true;
        }
        let end = self.stream.next_in.addr() - self.input.addr() + self.stream.avail_in as usize;
        if end > self.size as usize {
            self.pump(0);
            if self.stream.avail_in != 0 {
                // SAFETY: Only buffered writes leave pending input between
                // calls. Compact the initialized suffix, allowing overlap.
                unsafe {
                    ptr::copy(
                        self.stream.next_in,
                        self.input,
                        self.stream.avail_in as usize,
                    );
                }
            }
            self.stream.next_in = self.input;
        }
        self.stream.avail_in <= self.size
    }
}

// SAFETY: Private shim symbol. The shim supplies its own writable pointer
// slot and keeps the file exclusive through the matching end call.
#[unsafe(no_mangle)]
unsafe extern "C" fn rust_format_begin(file: Option<&mut File>, dest: *mut *mut c_char) -> c_int {
    let Some(f) = writer(file) else {
        return STREAM_ERROR;
    };
    if !f.init_write() || !f.zero() {
        return f.err;
    }
    if !f.vacate() && f.again != 0 {
        f.error(BUF_ERROR, c"stalled write on gzprintf");
        return f.err;
    }
    if f.err != OK && f.again == 0 {
        return f.err;
    }
    // SAFETY: vacate left the end of pending input within the first
    // half of the allocation. gzbuffer caps size at INT_MAX.
    unsafe {
        *dest = f
            .stream
            .next_in
            .add(f.stream.avail_in as usize)
            .cast_mut()
            .cast();
    }
    f.size as c_int
}

// SAFETY: Private shim symbol. Only called after a successful begin.
// vsnprintf initialized len bytes whenever 0 < len < size.
#[unsafe(no_mangle)]
unsafe extern "C" fn rust_format_end(f: &mut File, len: c_int) -> c_int {
    if len <= 0 || len as u32 >= f.size {
        return 0;
    }
    f.stream.avail_in += len as u32;
    f.x.pos = f.x.pos.wrapping_add(len.into());
    f.vacate();
    if f.err != OK && f.again == 0 {
        f.err
    } else {
        len
    }
}
