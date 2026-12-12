//! One-shot compression adapted from compress.c.
use super::*;

// SAFETY: Unique zlib.h export. The caller supplies readable input,
// writable output and a writable, initialized size_t capacity, or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn compress2_z(
    dest: *mut u8,
    dest_len: *mut usize,
    source: *const u8,
    mut len: usize,
    level: c_int,
) -> c_int {
    if (len != 0 && source.is_null()) || dest_len.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: The checked length pointer contains the output capacity.
    let capacity = unsafe { *dest_len };
    if capacity != 0 && dest.is_null() {
        return STREAM_ERROR;
    }
    let mut left = capacity;
    let mut stream = Stream {
        next_in: source,
        next_out: dest,
        ..Stream::default()
    };
    let s = &raw mut stream;
    // SAFETY: Clear the caller's result before init, even for invalid levels.
    // The local stream has a stable address and initialized allocator fields.
    let rc = unsafe {
        *dest_len = 0;
        deflateInit_(s, level, crate::zlibVersion(), size_of::<Stream>() as c_int)
    };
    if rc != OK {
        return rc;
    }
    let err = loop {
        if stream.avail_out == 0 {
            stream.avail_out = left.min(c_uint::MAX as usize) as c_uint;
            left -= stream.avail_out as usize;
        }
        if stream.avail_in == 0 {
            stream.avail_in = len.min(c_uint::MAX as usize) as c_uint;
            len -= stream.avail_in as usize;
        }
        // SAFETY: Both cursors stay within the caller's advertised buffers.
        // Null pointers are forwarded only with zero available bytes.
        let rc = unsafe { stream::deflate(s, if len == 0 { 4 } else { 0 }) };
        if rc != OK {
            break rc;
        }
    };
    // SAFETY: The writable result receives the produced length on error
    // as well as success. Release every successful init exactly once.
    unsafe {
        *dest_len = capacity - left - stream.avail_out as usize;
        deflateEnd(s);
    }
    if err == 1 { OK } else { err }
}

// SAFETY: Unique zlib.h export with unsigned long lengths. The caller
// supplies the compress2_z buffers and a writable capacity or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn compress2(
    dest: *mut u8,
    dest_len: *mut c_ulong,
    source: *const u8,
    len: c_ulong,
    level: c_int,
) -> c_int {
    if dest_len.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: The local size_t capacity covers the original unsigned long
    // and the output count cannot exceed that original bound.
    unsafe {
        let mut got = *dest_len as usize;
        let rc = compress2_z(dest, &mut got, source, len as usize, level);
        *dest_len = got as c_ulong;
        rc
    }
}

// SAFETY: Unique zlib.h export with the buffer contract of compress2_z.
#[unsafe(no_mangle)]
unsafe extern "C" fn compress_z(
    dest: *mut u8,
    dest_len: *mut usize,
    source: *const u8,
    len: usize,
) -> c_int {
    // SAFETY: Forward the caller buffers unchanged at the default level.
    unsafe { compress2_z(dest, dest_len, source, len, -1) }
}

// SAFETY: Unique zlib.h export with the buffer contract of compress2.
#[unsafe(no_mangle)]
unsafe extern "C" fn compress(
    dest: *mut u8,
    dest_len: *mut c_ulong,
    source: *const u8,
    len: c_ulong,
) -> c_int {
    // SAFETY: Forward the caller buffers unchanged at the default level.
    unsafe { compress2(dest, dest_len, source, len, -1) }
}
