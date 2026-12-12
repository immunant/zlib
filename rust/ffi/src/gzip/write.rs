//! Gzip write ABI, including caller range loans.
use super::*;

// SAFETY: Unique zlib.h symbol. For valid lengths the caller lends a
// readable source separate from the file for the duration of the call.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzwrite(
    file: Option<&mut File>,
    buf: *const core::ffi::c_void,
    len: c_uint,
) -> c_int {
    // SAFETY: The caller lends len readable bytes for a valid request.
    file.map_or(0, |f| unsafe {
        f.call(buf.cast_mut().cast(), |d| d.write(len))
    })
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
    // SAFETY: The caller lends the readable product if representable.
    file.map_or(0, |f| unsafe {
        f.call(buf.cast_mut().cast(), |d| d.write_items(size, count))
    })
}

// SAFETY: Unique zlib.h symbol. The handle is exclusively lent or null.
#[unsafe(no_mangle)]
extern "C" fn gzputc(file: Option<&mut File>, ch: c_int) -> c_int {
    let byte = ch as u8;
    // SAFETY: The local byte is readable throughout the synchronous operation.
    file.map_or(-1, |f| unsafe {
        f.call((&raw const byte).cast_mut(), |d| d.put(byte))
    })
}

// SAFETY: Unique zlib.h symbol. A writable handle receives a readable,
// terminated string outside the handle's allocations.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzputs(file: Option<&mut File>, s: *const c_char) -> c_int {
    // SAFETY: The caller lends a terminated string for the duration of the write.
    file.map_or(-1, |f| unsafe {
        f.call(s.cast_mut().cast(), |d| {
            d.puts(|| CStr::from_ptr(s).to_bytes().len())
        })
    })
}

// SAFETY: Unique zlib.h export. The handle is exclusively lent or null.
#[unsafe(no_mangle)]
extern "C" fn gzflush(file: Option<&mut File>, flush: c_int) -> c_int {
    // SAFETY: Flush uses only private storage.
    file.map_or(STREAM_ERROR, |f| unsafe {
        f.call(ptr::null_mut(), |d| d.flush(flush))
    })
}

// SAFETY: Unique zlib.h export. The handle is exclusively lent or null.
#[unsafe(no_mangle)]
extern "C" fn gzsetparams(file: Option<&mut File>, level: c_int, strategy: c_int) -> c_int {
    // SAFETY: The embedded codec and private buffers remain exclusively lent.
    file.map_or(STREAM_ERROR, |f| unsafe {
        f.call(ptr::null_mut(), |d| d.params(level, strategy))
    })
}

// SAFETY: Private shim symbol. The shim supplies its own writable pointer
// slot and keeps the file exclusive through the matching end call.
#[unsafe(no_mangle)]
unsafe extern "C" fn rust_format_begin(file: Option<&mut File>, dest: *mut *mut c_char) -> c_int {
    let Some(f) = file else {
        return STREAM_ERROR;
    };
    // SAFETY: The shim supplies a writable pointer slot. On success the driver
    // reserves size bytes at the returned offset within the doubled input buffer.
    unsafe {
        match f.call(ptr::null_mut(), |d| d.format_begin()) {
            Ok((offset, size)) => {
                *dest = f.data.input.add(offset).cast();
                size
            }
            Err(rc) => rc,
        }
    }
}

// SAFETY: Private shim symbol. Only called after a successful begin.
// vsnprintf initialized len bytes whenever 0 < len < size.
#[unsafe(no_mangle)]
unsafe extern "C" fn rust_format_end(f: &mut File, len: c_int) -> c_int {
    // SAFETY: The shim initialized the bytes returned by vsnprintf on success.
    unsafe { f.call(ptr::null_mut(), |d| d.format_end(len)) }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
