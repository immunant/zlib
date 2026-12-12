//! Gzip read ABI, including caller range loans.
use super::*;

// SAFETY: Unique zlib.h symbol. For valid lengths, the caller provides
// writable output separate from the borrowed file.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzread(
    file: Option<&mut File>,
    buf: *mut core::ffi::c_void,
    len: c_uint,
) -> c_int {
    // SAFETY: The caller lends len writable bytes when the count is valid.
    file.map_or(-1, |f| unsafe { f.call(buf.cast(), |d| d.read(len)) })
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
    // SAFETY: The range covers size * count bytes for a representable product.
    file.map_or(0, |f| unsafe {
        f.call(buf.cast(), |d| d.read_items(size, count))
    })
}

// SAFETY: Unique zlib.h symbol with a nullable exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzgetc(file: Option<&mut File>) -> c_int {
    get_byte(file)
}

fn get_byte(file: Option<&mut File>) -> c_int {
    let mut byte = 0;
    // SAFETY: The fallback destination covers one byte and stays live through get.
    file.map_or(-1, |f| unsafe { f.call(&raw mut byte, |d| d.get()) })
}

// SAFETY: Unique historical alias with the same handle contract.
#[unsafe(no_mangle)]
extern "C" fn gzgetc_(file: Option<&mut File>) -> c_int {
    get_byte(file)
}

// SAFETY: Unique zlib.h symbol with a nullable exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzungetc(ch: c_int, file: Option<&mut File>) -> c_int {
    // SAFETY: Pushback affects only the private output buffer.
    file.map_or(-1, |f| unsafe { f.call(ptr::null_mut(), |d| d.unget(ch)) })
}

// SAFETY: Unique zlib.h export. A non-null destination covers len bytes
// when len is positive and is distinct from the private file storage.
#[unsafe(no_mangle)]
unsafe extern "C" fn gzgets(file: Option<&mut File>, buf: *mut c_char, len: c_int) -> *mut c_char {
    if buf.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: The caller supplies len bytes including space for the terminator.
    if file.is_some_and(|f| unsafe { f.call(buf.cast(), |d| d.line(len)) }) {
        buf
    } else {
        ptr::null_mut()
    }
}

// SAFETY: Unique zlib.h symbol with a nullable exclusive handle.
#[unsafe(no_mangle)]
extern "C" fn gzdirect(file: Option<&mut File>) -> c_int {
    // SAFETY: Detection uses only private buffers.
    i32::from(file.is_some_and(|f| unsafe { f.call(ptr::null_mut(), |d| d.direct()) }))
}
