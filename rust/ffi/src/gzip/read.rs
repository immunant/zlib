//! Transparent, compressed and concatenated input adapted from gzread.c.
use super::*;
use crate::inflate::{inflate, inflateInit2_, inflateReset};

const LOOK: i32 = 0;
const GZIP: i32 = 2;

impl File {
    // SAFETY: buf is writable for len bytes outside the file structure.
    unsafe fn load(&mut self, buf: *mut u8, len: u32) -> (u32, bool) {
        self.again = 0;
        let mut have = 0;
        // SAFETY: Each read fits both the remaining capacity and the CRT
        // count type. errno belongs to the calling thread.
        unsafe {
            *errno_slot() = 0;
            loop {
                let want = (len - have).min(1 << 30);
                let n = libc::read(self.fd, buf.add(have as usize).cast(), want as _);
                if n < 0 {
                    let code = *errno_slot();
                    if have != 0 && (code == libc::EAGAIN || code == libc::EWOULDBLOCK) {
                        self.again = 1;
                        return (have, true);
                    }
                    self.io_error();
                    return (have, false);
                }
                if n == 0 {
                    self.eof = 1;
                    break;
                }
                have += n as u32;
                if have == len {
                    break;
                }
            }
        }
        (have, true)
    }

    fn avail(&mut self) -> bool {
        if !matches!(self.err, OK | BUF_ERROR) {
            return false;
        }
        if self.eof == 0 {
            let n = self.stream.avail_in;
            // SAFETY: Preserve any unread suffix in the input allocation.
            // It can overlap its destination. Fill only the remaining space.
            unsafe {
                if n != 0 {
                    ptr::copy(self.stream.next_in, self.input, n as usize);
                }
                let (got, ok) = self.load(self.input.add(n as usize), self.size - n);
                if !ok {
                    return false;
                }
                self.stream.avail_in += got;
                self.stream.next_in = self.input;
            }
        }
        true
    }

    fn look(&mut self) -> bool {
        // SAFETY: File owns both allocations and its embedded stream.
        // Initialize the decoder only once, and access input solely within
        // the initialized prefix produced by avail.
        unsafe {
            if self.size == 0 {
                let input = libc::malloc(self.want as usize);
                let output = libc::malloc(2 * self.want as usize);
                if input.is_null()
                    || output.is_null()
                    || inflateInit2_(
                        &raw mut self.stream,
                        31,
                        crate::zlibVersion(),
                        size_of::<Stream>() as i32,
                    ) != OK
                {
                    libc::free(output);
                    libc::free(input);
                    self.error(MEM_ERROR, c"");
                    return false;
                }
                self.input = input.cast();
                self.output = output.cast();
                self.size = self.want;
            }
            if self.direct == -1 || self.junk == 0 {
                inflateReset(&raw mut self.stream);
                self.how = GZIP;
                self.junk = i32::from(self.junk != -1);
                self.direct = 0;
                return true;
            }
            if !self.avail() {
                return false;
            }
            let n = self.stream.avail_in as usize;
            if n == 0 || (self.again != 0 && n < 4) {
                return true;
            }
            let p = self.stream.next_in;
            if n >= 4 && matches!(p.cast::<[u8; 4]>().read(), [31, 139, 8, 0..=31]) {
                inflateReset(&raw mut self.stream);
                self.how = GZIP;
                self.junk = 1;
                self.direct = 0;
            } else {
                self.x.next = self.output;
                ptr::copy_nonoverlapping(p, self.output, n);
                self.x.have = n as u32;
                self.stream.avail_in = 0;
                self.how = COPY;
            }
        }
        true
    }

    // SAFETY: dest is writable for len bytes, disjoint from the compressed
    // input. The caller drains x.have before relinquishing external output.
    unsafe fn decompress(&mut self, dest: *mut u8, len: u32) -> bool {
        self.stream.next_out = dest;
        self.stream.avail_out = len;
        let mut rc = OK;
        while self.stream.avail_out != 0 {
            if self.stream.avail_in == 0 && !self.avail() {
                rc = self.err;
                break;
            }
            if self.stream.avail_in == 0 {
                if self.again == 0 {
                    self.error(BUF_ERROR, c"unexpected end of file");
                }
                break;
            }
            // SAFETY: avail supplies initialized compressed input to a live
            // decoder. The output cursor stays inside the provided range.
            rc = unsafe { inflate(&raw mut self.stream, 0) };
            if self.stream.avail_out < len {
                self.junk = 0;
            }
            match rc {
                1 => {
                    self.junk = 0;
                    self.how = LOOK;
                    rc = OK;
                    break;
                }
                STREAM_ERROR | 2 => {
                    self.error(STREAM_ERROR, c"internal error: inflate stream corrupt");
                    break;
                }
                MEM_ERROR => {
                    self.error(MEM_ERROR, c"");
                    break;
                }
                DATA_ERROR => {
                    if self.junk == 1 {
                        self.stream.avail_in = 0;
                        self.eof = 1;
                        self.how = LOOK;
                        rc = OK;
                    } else {
                        let msg = if self.stream.msg.is_null() {
                            c"compressed data error"
                        } else {
                            // SAFETY: inflate returns a static terminated message.
                            unsafe { CStr::from_ptr(self.stream.msg) }
                        };
                        self.error(DATA_ERROR, msg);
                    }
                    break;
                }
                _ => {}
            }
        }
        self.x.have = len - self.stream.avail_out;
        self.x.next = dest;
        rc == OK
    }

    fn fetch(&mut self) -> bool {
        loop {
            match self.how {
                LOOK => {
                    if !self.look() {
                        return false;
                    }
                    if self.how == LOOK {
                        return true;
                    }
                }
                COPY => {
                    // SAFETY: The private output buffer has twice size bytes.
                    let (n, ok) = unsafe { self.load(self.output, self.size * 2) };
                    self.x.have = n;
                    self.x.next = self.output;
                    return ok;
                }
                _ => {
                    // SAFETY: Private output stays live until close.
                    if !unsafe { self.decompress(self.output, self.size * 2) } {
                        return false;
                    }
                }
            }
            if self.x.have != 0 || self.exhausted() {
                return true;
            }
        }
    }

    fn exhausted(&self) -> bool {
        self.eof != 0 && self.stream.avail_in == 0
    }

    fn skip_bytes(&mut self) -> bool {
        while self.skip != 0 {
            if self.x.have != 0 {
                let n = self.skip.min(self.x.have.into()) as u32;
                self.x.take(n);
                self.skip -= i64::from(n);
            } else if self.exhausted() {
                break;
            } else if !self.fetch() {
                return false;
            }
        }
        true
    }

    // SAFETY: The caller lends buf for len writable bytes, distinct from
    // the file and all its private buffers. Zero length permits null.
    unsafe fn read_data(&mut self, buf: *mut u8, len: usize) -> usize {
        if len == 0 || !self.skip_bytes() {
            return 0;
        }
        let mut got = 0;
        while got < len {
            let n = (len - got).min(u32::MAX as usize) as u32;
            // SAFETY: got counts completed writes, leaving at least n bytes.
            let dst = unsafe { buf.add(got) };
            if self.x.have != 0 {
                let count = n.min(self.x.have);
                // SAFETY: have covers initialized private bytes. The fast
                // path below never leaves caller storage in the cursor.
                unsafe {
                    ptr::copy_nonoverlapping(self.x.next, dst, count as usize);
                }
                self.x.take(count);
                got += count as usize;
                if self.err != OK {
                    break;
                }
            } else if self.exhausted() {
                break;
            } else if self.how == LOOK || n < self.size * 2 {
                if !self.fetch() && self.x.have == 0 {
                    break;
                }
            } else {
                // SAFETY: Forward at most the caller's remaining capacity,
                // consuming the entire produced prefix before returning.
                let (count, ok) = unsafe {
                    if self.how == COPY {
                        self.load(dst, n)
                    } else {
                        let ok = self.decompress(dst, n);
                        let count = self.x.have;
                        self.x.have = 0;
                        self.x.next = self.output;
                        (count, ok)
                    }
                };
                got += count as usize;
                self.x.pos = self.x.pos.wrapping_add(count.into());
                if !ok {
                    break;
                }
            }
        }
        if got < len && self.eof != 0 {
            self.past = 1;
        }
        got
    }
}

fn reader(file: Option<&mut File>) -> Option<&mut File> {
    let f = file?;
    if f.mode != READ || (!matches!(f.err, OK | BUF_ERROR) && f.again == 0) {
        return None;
    }
    f.clear();
    Some(f)
}

// SAFETY: Unique zlib.h symbol. For valid lengths, the caller provides
// writable output separate from the borrowed file.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzread(
    file: Option<&mut File>,
    buf: *mut core::ffi::c_void,
    len: c_uint,
) -> c_int {
    let Some(f) = reader(file) else {
        return -1;
    };
    if len > i32::MAX as u32 {
        f.error(STREAM_ERROR, c"request does not fit in an int");
        return -1;
    }
    // SAFETY: Pass through the checked capacity and exclusive buffer.
    let n = unsafe { f.read_data(buf.cast(), len as usize) };
    if n == 0 {
        if !matches!(f.err, OK | BUF_ERROR) {
            return -1;
        }
        if f.again != 0 {
            f.io_error();
            return -1;
        }
    }
    n as i32
}

// SAFETY: Unique zlib.h symbol. The caller supplies writable item storage
// outside the file if the requested byte count is representable.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzfread(
    buf: *mut core::ffi::c_void,
    size: usize,
    count: usize,
    file: Option<&mut File>,
) -> usize {
    let Some(f) = reader(file) else {
        return 0;
    };
    let Some(len) = size.checked_mul(count) else {
        f.error(STREAM_ERROR, c"request does not fit in a size_t");
        return 0;
    };
    if len == 0 {
        return 0;
    }
    // SAFETY: The product fits the caller's advertised buffer.
    unsafe { f.read_data(buf.cast(), len) / size }
}

// SAFETY: Unique zlib.h symbol with a nullable exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzgetc(file: Option<&mut File>) -> c_int {
    let Some(f) = reader(file) else {
        return -1;
    };
    if f.x.have != 0 {
        // SAFETY: A nonempty cursor points at initialized private output.
        let byte = unsafe { *f.x.next };
        f.x.take(1);
        return byte.into();
    }
    let mut byte = 0;
    // SAFETY: read_data can write at most one byte to this local.
    if unsafe { f.read_data(&mut byte, 1) } == 1 {
        byte.into()
    } else {
        -1
    }
}

// SAFETY: Unique historical alias with the same handle contract.
#[unsafe(no_mangle)]
extern "C" fn gzgetc_(file: Option<&mut File>) -> c_int {
    gzgetc(file)
}

// SAFETY: Unique zlib.h symbol with a nullable exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzungetc(ch: c_int, file: Option<&mut File>) -> c_int {
    let Some(f) = file.filter(|f| f.mode == READ) else {
        return -1;
    };
    if f.how == LOOK && f.x.have == 0 {
        f.look();
    }
    let Some(f) = reader(Some(f)) else {
        return -1;
    };
    if !f.skip_bytes() || ch < 0 {
        return -1;
    }
    let capacity = f.size * 2;
    if f.x.have == capacity {
        f.error(DATA_ERROR, c"out of room to push characters");
        return -1;
    }
    // SAFETY: Nonempty buffered output lies in the private output array.
    // Move it up if necessary to free one slot preceding the first byte.
    unsafe {
        if f.x.have == 0 {
            f.x.next = f.output.add(capacity as usize);
        } else if f.x.next == f.output {
            f.x.next = f.output.add((capacity - f.x.have) as usize);
            ptr::copy(f.output, f.x.next, f.x.have as usize);
        }
        f.x.next = f.x.next.sub(1);
        *f.x.next = ch as u8;
    }
    f.x.have += 1;
    f.x.pos = f.x.pos.wrapping_sub(1);
    f.past = 0;
    ch
}

// SAFETY: Unique zlib.h export. A non-null destination covers len bytes
// when len is positive and is distinct from the private file storage.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzgets(file: Option<&mut File>, buf: *mut c_char, len: c_int) -> *mut c_char {
    if buf.is_null() || len < 1 {
        return ptr::null_mut();
    }
    let Some(f) = reader(file) else {
        return ptr::null_mut();
    };
    if !f.skip_bytes() {
        return ptr::null_mut();
    }
    let mut got = 0;
    let limit = len as usize - 1;
    while got < limit {
        if f.x.have == 0 && !f.fetch() {
            break;
        }
        if f.x.have == 0 {
            f.past = 1;
            break;
        }
        let max = (limit - got).min(f.x.have as usize);
        // SAFETY: Only search the initialized output prefix. Leave one
        // byte for the terminator even if no newline is found.
        unsafe {
            let end = libc::memchr(f.x.next.cast(), 10, max);
            let n = if end.is_null() {
                max
            } else {
                end.addr() - f.x.next.addr() + 1
            };
            ptr::copy_nonoverlapping(f.x.next, buf.add(got).cast(), n);
            f.x.take(n as u32);
            got += n;
            if !end.is_null() {
                break;
            }
        }
    }
    if got == 0 {
        return ptr::null_mut();
    }
    // SAFETY: got is at most len - 1.
    unsafe {
        *buf.add(got) = 0;
    }
    buf
}

// SAFETY: Unique zlib.h symbol with a nullable exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzdirect(file: Option<&mut File>) -> c_int {
    let Some(f) = file else {
        return 0;
    };
    if f.mode == READ && f.how == LOOK && f.x.have == 0 {
        f.look();
    }
    i32::from(f.direct == 1)
}
