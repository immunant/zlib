//! gzip file handles, offsets and buffering, adapted from gzlib.c.
use crate::{Offset, stream::*};
use core::{
    ffi::{CStr, c_char, c_int, c_uint},
    ptr,
};
use zlib_core::gzip::{Access, Buffered, Options};

/// The first three fields of gzFile_s are accessed by the public gzgetc macro.
#[derive(Default)]
#[repr(C)]
pub(crate) struct Cursor {
    pub have: u32,
    pub next: *mut u8,
    pub pos: i64,
}

impl Cursor {
    // The public macro may advance next between calls. Import its current range.
    fn take(&mut self, requested: u32) {
        let mut range = Buffered {
            available: self.have,
            position: self.pos,
        };
        self.next = self.next.wrapping_add(range.take(requested) as usize);
        self.have = range.available;
        self.pos = range.position;
    }
}

const READ: i32 = 7247;
const WRITE: i32 = 31153;
const COPY: i32 = 1;
const BUF_ERROR: i32 = -5;
const ERRNO: i32 = -1;

// Preserve the gzFile_s prefix, including the fields used directly by
// the gzgetc macro. Allocate the stream in place at its final address.
#[repr(C)]
struct File {
    x: Cursor,
    mode: i32,
    fd: i32,
    path: *mut c_char,
    size: u32,
    want: u32,
    input: *mut u8,
    output: *mut u8,
    direct: i32,
    junk: i32,
    how: i32,
    again: i32,
    start: i64,
    eof: i32,
    past: i32,
    level: i32,
    strategy: i32,
    reset: i32,
    skip: i64,
    err: i32,
    msg: *mut c_char,
    stream: Stream,
}

fn seek(fd: c_int, offset: i64, whence: c_int) -> i64 {
    // SAFETY: No pointer arguments. The CRT reports errors for bad offsets.
    unsafe {
        #[cfg(any(windows, all(target_os = "linux", target_env = "gnu")))]
        {
            libc::lseek64(fd, offset, whence)
        }
        #[cfg(not(any(windows, all(target_os = "linux", target_env = "gnu"))))]
        {
            libc::lseek(fd, offset as libc::off_t, whence) as i64
        }
    }
}

impl File {
    fn clear(&mut self) {
        if !self.msg.is_null() {
            // SAFETY: Non-null messages are uniquely owned malloc strings.
            unsafe {
                libc::free(self.msg.cast());
            }
            self.msg = ptr::null_mut();
        }
        self.err = OK;
    }

    fn error(&mut self, code: i32, text: &CStr) {
        self.clear();
        if code != BUF_ERROR && self.again == 0 {
            self.x.have = 0;
        }
        self.err = code;
        if code == MEM_ERROR {
            return;
        }
        // SAFETY: The path remains valid throughout the handle lifetime.
        // Both strings are terminated. Allocate room for the separator
        // and one terminator, then copy into disjoint ranges.
        unsafe {
            let path = CStr::from_ptr(self.path).to_bytes();
            let msg = text.to_bytes_with_nul();
            let Some(size) = path
                .len()
                .checked_add(msg.len() + 2)
                .filter(|&n| n <= isize::MAX as usize)
            else {
                self.err = MEM_ERROR;
                return;
            };
            let p = libc::malloc(size).cast::<u8>();
            if p.is_null() {
                self.err = MEM_ERROR;
                return;
            }
            ptr::copy_nonoverlapping(path.as_ptr(), p, path.len());
            ptr::copy_nonoverlapping(b": ".as_ptr(), p.add(path.len()), 2);
            ptr::copy_nonoverlapping(msg.as_ptr(), p.add(path.len() + 2), msg.len());
            self.msg = p.cast();
        }
    }

    fn restart(&mut self) {
        self.x.have = 0;
        self.x.pos = 0;
        self.eof = 0;
        self.past = 0;
        self.how = 0;
        self.junk = -1;
        self.reset = 0;
        self.again = 0;
        self.skip = 0;
        self.clear();
        self.stream.avail_in = 0;
    }

    fn rewind(&mut self) -> i32 {
        if self.mode != READ
            || !matches!(self.err, OK | BUF_ERROR)
            || seek(self.fd, self.start, libc::SEEK_SET) == -1
        {
            return -1;
        }
        self.restart();
        0
    }

    fn tell(&self) -> i64 {
        self.x
            .pos
            .wrapping_add(if self.past != 0 { 0 } else { self.skip })
    }

    fn seek(&mut self, mut offset: i64, whence: i32) -> i64 {
        if !matches!(self.err, OK | BUF_ERROR) {
            return -1;
        }
        match whence {
            libc::SEEK_SET => offset = offset.wrapping_sub(self.x.pos),
            libc::SEEK_CUR => {
                if self.past == 0 {
                    offset = offset.wrapping_add(self.skip);
                }
                self.skip = 0;
            }
            _ => return -1,
        }
        let target = self.x.pos.wrapping_add(offset);
        if self.mode == READ && self.how == COPY && target >= 0 {
            if seek(
                self.fd,
                offset.wrapping_sub(self.x.have.into()),
                libc::SEEK_CUR,
            ) == -1
            {
                return -1;
            }
            self.x.have = 0;
            self.eof = 0;
            self.past = 0;
            self.skip = 0;
            self.clear();
            self.stream.avail_in = 0;
            self.x.pos = target;
            return target;
        }
        if offset < 0 {
            if self.mode != READ || target < 0 || self.rewind() != 0 {
                return -1;
            }
            offset = target;
        }
        if self.mode == READ {
            let n = offset.min(self.x.have.into()) as u32;
            self.x.take(n);
            offset -= i64::from(n);
        }
        self.skip = offset;
        target
    }
}

// SAFETY: The caller supplies a readable path and mode or null. For
// descriptor opens the path is a temporary printable identifier.
// Only gzopen_w sets wide, passing a terminated wchar_t string.
unsafe fn open(path: *const c_char, fd: i32, mode: *const c_char, wide: bool) -> *mut File {
    if path.is_null() || mode.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: The checked strings are terminated. All File fields accept
    // zero, including nullable C callbacks. The copied path is owned until
    // close. Release both allocations on failure, retaining the caller fd.
    unsafe {
        let p = libc::malloc(size_of::<File>()).cast::<File>();
        if p.is_null() {
            return p;
        }
        let Some(options) = Options::parse(CStr::from_ptr(mode).to_bytes()) else {
            libc::free(p.cast());
            return ptr::null_mut();
        };
        p.write_bytes(0, 1);
        let f = &mut *p;
        f.mode = if options.access == Access::Read {
            READ
        } else {
            WRITE
        };
        f.level = options.level;
        f.strategy = options.strategy;
        f.direct = options.direct;
        f.want = 8192;
        let len = if wide {
            #[cfg(windows)]
            {
                libc::wcstombs(ptr::null_mut(), path.cast(), 0)
            }
            #[cfg(not(windows))]
            {
                unreachable!()
            }
        } else {
            CStr::from_ptr(path).to_bytes().len()
        };
        if len >= isize::MAX as usize {
            libc::free(p.cast());
            return ptr::null_mut();
        }
        f.path = libc::malloc(len + 1).cast();
        if f.path.is_null() {
            libc::free(p.cast());
            return ptr::null_mut();
        }
        if wide {
            #[cfg(windows)]
            {
                if libc::wcstombs(f.path, path.cast(), len + 1) != len {
                    libc::free(f.path.cast());
                    libc::free(p.cast());
                    return ptr::null_mut();
                }
                *f.path.add(len) = 0;
            }
        } else {
            ptr::copy_nonoverlapping(path, f.path, len + 1);
        }
        let mut flags = if f.mode == READ {
            libc::O_RDONLY
        } else {
            libc::O_WRONLY
                | libc::O_CREAT
                | (if options.exclusive { libc::O_EXCL } else { 0 })
                | (if options.access == Access::Append {
                    libc::O_APPEND
                } else {
                    libc::O_TRUNC
                })
        };
        #[cfg(unix)]
        {
            if options.nonblocking {
                flags |= libc::O_NONBLOCK;
            }
            if options.cloexec {
                flags |= libc::O_CLOEXEC;
            }
        }
        #[cfg(target_os = "linux")]
        {
            flags |= libc::O_LARGEFILE;
        }
        #[cfg(windows)]
        {
            flags |= libc::O_BINARY;
        }
        f.fd = if fd == -1 {
            #[cfg(windows)]
            {
                if wide {
                    libc::wopen(path.cast(), flags, 0o600 as c_int)
                } else {
                    libc::open(path, flags, 0o666 as c_int)
                }
            }
            #[cfg(not(windows))]
            {
                libc::open(path, flags, 0o666 as c_int)
            }
        } else {
            #[cfg(unix)]
            {
                if options.nonblocking {
                    libc::fcntl(
                        fd,
                        libc::F_SETFL,
                        libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK,
                    );
                }
                if options.cloexec {
                    libc::fcntl(
                        fd,
                        libc::F_SETFD,
                        libc::fcntl(fd, libc::F_GETFD) | libc::O_CLOEXEC,
                    );
                }
            }
            fd
        };
        if f.fd == -1 {
            libc::free(f.path.cast());
            libc::free(p.cast());
            return ptr::null_mut();
        }
        if options.access == Access::Append {
            seek(f.fd, 0, libc::SEEK_END);
        }
        if f.mode == READ {
            f.start = seek(f.fd, 0, libc::SEEK_CUR).max(0);
        }
        f.restart();
        p
    }
}

// SAFETY: Unique zlib.h export. Path and mode are C strings or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzopen(path: *const c_char, mode: *const c_char) -> *mut File {
    // SAFETY: Forward both strings unchanged with the new-file sentinel.
    unsafe { open(path, -1, mode, false) }
}

// SAFETY: Unique large-file alias with the same string contract.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzopen64(path: *const c_char, mode: *const c_char) -> *mut File {
    // SAFETY: Both open variants use the same large-file flags.
    unsafe { open(path, -1, mode, false) }
}

// SAFETY: Unique zlib.h export. The caller transfers a descriptor on
// success and supplies a C mode string or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzdopen(fd: c_int, mode: *const c_char) -> *mut File {
    if fd == -1 {
        return ptr::null_mut();
    }
    // SAFETY: The temporary allocation holds "<fd:", a signed decimal
    // int, '>' and NUL. open copies the path before the allocation is freed.
    unsafe {
        let len = 7 + 3 * size_of::<c_int>();
        let path = libc::malloc(len).cast::<c_char>();
        if path.is_null() {
            return ptr::null_mut();
        }
        libc::snprintf(path, len, c"<fd:%d>".as_ptr(), fd);
        let file = open(path, fd, mode, false);
        libc::free(path.cast());
        file
    }
}

// SAFETY: Each export below has a unique zlib.h symbol and accepts a
// nullable pointer to a handle exclusively lent for the call.
#[unsafe(no_mangle)]
extern "C" fn gzbuffer(file: Option<&mut File>, size: c_uint) -> c_int {
    let Some(f) = file else {
        return -1;
    };
    if f.size != 0 || size.checked_mul(2).is_none() {
        return -1;
    }
    f.want = size.max(8);
    0
}

// SAFETY: Unique zlib.h export with a nullable, exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzrewind(file: Option<&mut File>) -> c_int {
    file.map_or(-1, File::rewind)
}

// SAFETY: Unique zlib.h export with a nullable, exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzseek64(file: Option<&mut File>, offset: i64, whence: c_int) -> i64 {
    file.map_or(-1, |f| f.seek(offset, whence))
}

#[allow(clippy::useless_conversion)] // z_off_t can be 32-bit.
// SAFETY: Unique zlib.h export with a nullable, exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzseek(file: Option<&mut File>, offset: Offset, whence: c_int) -> Offset {
    Offset::try_from(gzseek64(file, offset.into(), whence)).unwrap_or(-1)
}

// SAFETY: Unique zlib.h export with a nullable handle.
#[unsafe(no_mangle)]
extern "C" fn gztell64(file: Option<&File>) -> i64 {
    file.map_or(-1, File::tell)
}

#[allow(clippy::useless_conversion)]
// SAFETY: Unique zlib.h export with a nullable handle.
#[unsafe(no_mangle)]
extern "C" fn gztell(file: Option<&File>) -> Offset {
    Offset::try_from(gztell64(file)).unwrap_or(-1)
}

// SAFETY: Unique zlib.h export with a nullable handle.
#[unsafe(no_mangle)]
extern "C" fn gzoffset64(file: Option<&File>) -> i64 {
    let Some(f) = file else {
        return -1;
    };
    let pos = seek(f.fd, 0, libc::SEEK_CUR);
    if pos != -1 && f.mode == READ {
        pos.wrapping_sub(f.stream.avail_in.into())
    } else {
        pos
    }
}

#[allow(clippy::useless_conversion)]
// SAFETY: Unique zlib.h export with a nullable handle.
#[unsafe(no_mangle)]
extern "C" fn gzoffset(file: Option<&File>) -> Offset {
    Offset::try_from(gzoffset64(file)).unwrap_or(-1)
}

// SAFETY: Unique zlib.h export with a nullable handle.
#[unsafe(no_mangle)]
extern "C" fn gzeof(file: Option<&File>) -> c_int {
    file.map_or(0, |f| if f.mode == READ { f.past } else { 0 })
}

// SAFETY: Unique zlib.h export. Any non-null result pointer is writable
// and separate from the borrowed handle.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzerror(file: Option<&File>, err: *mut c_int) -> *const c_char {
    let Some(f) = file else {
        return ptr::null();
    };
    if !err.is_null() {
        // SAFETY: The caller provides a writable integer.
        unsafe {
            *err = f.err;
        }
    }
    if f.err == MEM_ERROR {
        c"out of memory".as_ptr()
    } else if f.msg.is_null() {
        c"".as_ptr()
    } else {
        f.msg
    }
}

// SAFETY: Unique zlib.h export with a nullable, exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzclearerr(file: Option<&mut File>) {
    if let Some(f) = file {
        if f.mode == READ {
            f.eof = 0;
            f.past = 0;
        }
        f.clear();
    }
}

// SAFETY: Each CRT exposes the current thread's errno slot with this ABI.
unsafe extern "C" {
    #[cfg_attr(windows, link_name = "_errno")]
    #[cfg_attr(target_vendor = "apple", link_name = "__error")]
    #[cfg_attr(target_os = "linux", link_name = "__errno_location")]
    fn errno_slot() -> *mut c_int;
}

impl File {
    fn io_error(&mut self) {
        // SAFETY: errno is thread-local. The CRT's error string is copied
        // into handle-owned storage before making another strerror call.
        unsafe {
            let code = *errno_slot();
            self.again = i32::from(code == libc::EAGAIN || code == libc::EWOULDBLOCK);
            let text = libc::strerror(code);
            self.error(
                ERRNO,
                if text.is_null() {
                    c"stdio error (consult errno)"
                } else {
                    CStr::from_ptr(text)
                },
            );
        }
    }
}

mod read;
mod write;

// SAFETY: The pointer is a live exclusive handle or null. Only successful
// mode validation transfers ownership of the file and all its buffers.
unsafe fn close(p: *mut File, mode: i32) -> i32 {
    // SAFETY: The handle is live through the final stream cleanup. Each
    // allocation was made by malloc or is null. No references survive free.
    unsafe {
        let Some(f) = p.as_mut() else {
            return STREAM_ERROR;
        };
        if mode != 0 && f.mode != mode {
            return STREAM_ERROR;
        }
        let mut rc = if f.mode == WRITE {
            f.finish()
        } else if f.err == BUF_ERROR {
            BUF_ERROR
        } else {
            OK
        };
        if f.mode == READ && f.size != 0 {
            crate::inflate::inflateEnd(&raw mut f.stream);
        }
        libc::free(f.output.cast());
        libc::free(f.input.cast());
        f.clear();
        libc::free(f.path.cast());
        if libc::close(f.fd) != 0 {
            rc = ERRNO;
        }
        libc::free(p.cast());
        rc
    }
}

// SAFETY: Unique zlib.h export. Caller transfers a live handle or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzclose(file: *mut File) -> c_int {
    // SAFETY: Accept either mode and consume the handle once.
    unsafe { close(file, 0) }
}

// SAFETY: Unique zlib.h export. Caller transfers a reader or lends a writer.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzclose_r(file: *mut File) -> c_int {
    // SAFETY: close checks the mode before taking ownership.
    unsafe { close(file, READ) }
}

// SAFETY: Unique zlib.h export. Caller transfers a writer or lends a reader.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzclose_w(file: *mut File) -> c_int {
    // SAFETY: close checks the mode before taking ownership.
    unsafe { close(file, WRITE) }
}

#[cfg(windows)]
// SAFETY: Unique Windows zlib.h symbol. Caller supplies a wide C path
// and narrow C mode string, or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzopen_w(path: *const libc::wchar_t, mode: *const c_char) -> *mut File {
    // SAFETY: The wide flag selects wcstombs and _wopen for this path.
    unsafe { open(path.cast(), -1, mode, true) }
}
