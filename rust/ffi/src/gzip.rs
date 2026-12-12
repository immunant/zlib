//! gzip file handles, offsets and buffering, adapted from gzlib.c.
use crate::{Offset, stream::*};
use core::{
    ffi::{CStr, c_char, c_int, c_uint},
    ptr,
};
use native::Native;
use zlib_core::gzip::file::{File as Driver, *};
mod native;
mod read;
mod write;

/// The first three fields of gzFile_s are accessed by the public gzgetc macro.
#[derive(Default)]
#[repr(C)]
pub(crate) struct Cursor {
    pub have: u32,
    pub next: *mut u8,
    pub pos: i64,
}

#[repr(C)]
struct File {
    x: Cursor,
    state: State,
    data: Resources,
    // Keep the original allocation size after packing the four logical flags.
    _reserved: [u8; 8],
}

// Keep the embedded stream at its final address across macro accesses.
#[repr(C)]
struct Resources {
    fd: i32,
    path: *mut c_char,
    input: *mut u8,
    output: *mut u8,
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
    // SAFETY: caller is either unused or lent for the full range of the
    // selected operation. The closure may only invoke that operation.
    unsafe fn call<R>(
        &mut self,
        caller: *mut u8,
        run: impl FnOnce(&mut Driver<'_, Native<'_>>) -> R,
    ) -> R {
        let s = &self.data.stream;
        let cursor = Cursors {
            pos: self.x.pos,
            have: self.x.have,
            next: self.x.next.addr().wrapping_sub(self.data.output.addr()),
            input: s.next_in.addr().wrapping_sub(self.data.input.addr()),
            output: s.next_out.addr().wrapping_sub(self.data.output.addr()),
            available: Available {
                input: s.avail_in,
                output: s.avail_out,
            },
        };
        let mut file = Driver {
            state: &mut self.state,
            cursor,
            io: Native {
                data: &mut self.data,
                caller,
            },
        };
        let result = run(&mut file);
        let c = file.cursor;
        self.x.pos = c.pos;
        self.x.have = c.have;
        self.x.next = self.data.output.wrapping_add(c.next);
        // Never retain caller storage. Reads reset the output range on
        // each decode. Writes publish the compressed output offset.
        let s = &mut self.data.stream;
        s.next_in = self.data.input.wrapping_add(c.input);
        s.next_out = self.data.output.wrapping_add(c.output);
        s.avail_in = c.available.input;
        s.avail_out = c.available.output;
        result
    }
}

// SAFETY: Each CRT exposes the current thread's errno slot with this ABI.
unsafe extern "C" {
    #[cfg_attr(windows, link_name = "_errno")]
    #[cfg_attr(target_vendor = "apple", link_name = "__error")]
    #[cfg_attr(target_os = "linux", link_name = "__errno_location")]
    fn errno_slot() -> *mut c_int;
}

// SAFETY: The caller supplies a readable path and mode or null. For
// descriptor opens the path is a temporary printable identifier.
// Only gzopen_w sets wide, passing a terminated wchar_t string.
unsafe fn open(path: *const c_char, fd: i32, mode: *const c_char, wide: bool) -> *mut File {
    if path.is_null() || mode.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: The caller lends both terminated strings. The opener
    // supplies distinct malloc records and releases them on failed attach.
    unsafe {
        zlib_core::gzip::file::open(
            CStr::from_ptr(mode).to_bytes(),
            size_of::<File>(),
            |size| ptr::NonNull::new(libc::malloc(size)),
            || {
                if wide {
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
                }
            },
            |record, name, len, options| {
                let p = record.as_ptr().cast::<File>();
                // All fields accept zero, including the initial enum values.
                p.write_bytes(0, 1);
                let f = &mut *p;
                f.state = State::new(options);
                f.data.path = name.as_ptr().cast();
                if wide {
                    #[cfg(windows)]
                    {
                        if libc::wcstombs(f.data.path, path.cast(), len + 1) != len {
                            return false;
                        }
                        *f.data.path.add(len) = 0;
                    }
                } else {
                    ptr::copy_nonoverlapping(path, f.data.path, len + 1);
                }
                let mut flags = if f.state.mode == Mode::Read {
                    libc::O_RDONLY
                } else {
                    libc::O_WRONLY
                        | libc::O_CREAT
                        | (if options.exclusive { libc::O_EXCL } else { 0 })
                        | (if options.access == zlib_core::gzip::Access::Append {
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
                f.data.fd = if fd == -1 {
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

                if f.data.fd == -1 {
                    return false;
                }
                f.state.opened(
                    options.access,
                    &mut Native {
                        data: &mut f.data,
                        caller: ptr::null_mut(),
                    },
                );

                true
            },
            |address| libc::free(address.as_ptr()),
        )
        .map_or(ptr::null_mut(), |p| p.as_ptr().cast())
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
        let len = descriptor_size(size_of::<c_int>());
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
    file.map_or(-1, |f| f.state.buffer(size))
}

// SAFETY: Unique zlib.h export with a nullable, exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzrewind(file: Option<&mut File>) -> c_int {
    // SAFETY: Rewind requires no caller buffer.
    file.map_or(-1, |f| unsafe { f.call(ptr::null_mut(), |d| d.rewind()) })
}

// SAFETY: Unique zlib.h export with a nullable, exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzseek64(file: Option<&mut File>, offset: i64, whence: c_int) -> i64 {
    seek_file(file, offset, whence)
}

fn seek_file(file: Option<&mut File>, offset: i64, whence: c_int) -> i64 {
    let origin = match whence {
        libc::SEEK_SET => Origin::Start,
        libc::SEEK_CUR => Origin::Current,
        _ => return -1,
    };
    // SAFETY: The descriptor and cursor belong to this exclusive file.
    file.map_or(-1, |f| unsafe {
        f.call(ptr::null_mut(), |d| d.seek(offset, origin))
    })
}

#[allow(clippy::useless_conversion)] // z_off_t can be 32-bit.
// SAFETY: Unique zlib.h export with a nullable, exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzseek(file: Option<&mut File>, offset: Offset, whence: c_int) -> Offset {
    Offset::try_from(seek_file(file, offset.into(), whence)).unwrap_or(-1)
}

// SAFETY: Unique zlib.h export with a nullable handle.
#[unsafe(no_mangle)]
extern "C" fn gztell64(file: Option<&File>) -> i64 {
    tell_file(file)
}

fn tell_file(file: Option<&File>) -> i64 {
    file.map_or(-1, |f| f.state.tell(f.x.pos))
}

#[allow(clippy::useless_conversion)]
// SAFETY: Unique zlib.h export with a nullable handle.
#[unsafe(no_mangle)]
extern "C" fn gztell(file: Option<&File>) -> Offset {
    Offset::try_from(tell_file(file)).unwrap_or(-1)
}

// SAFETY: Unique zlib.h export with a nullable handle.
#[unsafe(no_mangle)]
extern "C" fn gzoffset64(file: Option<&File>) -> i64 {
    file_offset(file)
}

fn file_offset(file: Option<&File>) -> i64 {
    let Some(f) = file else {
        return -1;
    };
    let pos = seek(f.data.fd, 0, libc::SEEK_CUR);

    f.state.offset(pos, f.data.stream.avail_in)
}

#[allow(clippy::useless_conversion)]
// SAFETY: Unique zlib.h export with a nullable handle.
#[unsafe(no_mangle)]
extern "C" fn gzoffset(file: Option<&File>) -> Offset {
    Offset::try_from(file_offset(file)).unwrap_or(-1)
}

// SAFETY: Unique zlib.h export with a nullable handle.
#[unsafe(no_mangle)]
extern "C" fn gzeof(file: Option<&File>) -> c_int {
    file.map_or(0, |f| i32::from(f.state.eof()))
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
            *err = f.state.err;
        }
    }
    if f.state.err == MEM_ERROR {
        c"out of memory".as_ptr()
    } else if f.data.msg.is_null() {
        c"".as_ptr()
    } else {
        f.data.msg
    }
}

// SAFETY: Unique zlib.h export with a nullable, exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzclearerr(file: Option<&mut File>) {
    if let Some(f) = file {
        // SAFETY: Clear touches only file-owned buffers.
        unsafe {
            f.call(ptr::null_mut(), |d| d.clear_error());
        }
    }
}

// SAFETY: The pointer is a live exclusive handle or null. Only successful
// mode validation transfers ownership of the file and all its buffers.
unsafe fn close(p: *mut File, mode: Option<Mode>) -> i32 {
    // SAFETY: The handle is live through the final stream cleanup. Each
    // allocation was made by malloc or is null. No references survive free.
    unsafe {
        let Some(f) = p.as_mut() else {
            return STREAM_ERROR;
        };

        let Some(rc) = f.call(ptr::null_mut(), |d| d.close(mode)) else {
            return STREAM_ERROR;
        };
        libc::free(p.cast());
        rc
    }
}

// SAFETY: Unique zlib.h export. Caller transfers a live handle or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzclose(file: *mut File) -> c_int {
    // SAFETY: Accept either mode and consume the handle once.
    unsafe { close(file, None) }
}

// SAFETY: Unique zlib.h export. Caller transfers a reader or lends a writer.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzclose_r(file: *mut File) -> c_int {
    // SAFETY: close checks the mode before taking ownership.
    unsafe { close(file, Some(Mode::Read)) }
}

// SAFETY: Unique zlib.h export. Caller transfers a writer or lends a reader.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzclose_w(file: *mut File) -> c_int {
    // SAFETY: close checks the mode before taking ownership.
    unsafe { close(file, Some(Mode::Write)) }
}

#[cfg(windows)]
// SAFETY: Unique Windows zlib.h symbol. Caller supplies a wide C path
// and narrow C mode string, or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzopen_w(path: *const libc::wchar_t, mode: *const c_char) -> *mut File {
    // SAFETY: The wide flag selects wcstombs and _wopen for this path.
    unsafe { open(path.cast(), -1, mode, true) }
}
