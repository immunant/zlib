//! One-shot compression adapted from compress.c.
use super::*;

// SAFETY: Unique zlib.h export. The caller supplies readable input,
// writable output and a writable, initialized size_t capacity, or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn compress2_z(
    dest: *mut u8,
    dest_len: *mut usize,
    source: *const u8,
    len: usize,
    level: c_int,
) -> c_int {
    // SAFETY: The private adapter accepts the same caller ranges.
    unsafe { encode(dest, dest_len, source, len, level) }
}

// SAFETY: Requires the storage contract of compress2_z.
unsafe fn encode(
    dest: *mut u8,
    dest_len: *mut usize,
    source: *const u8,
    len: usize,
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
    // SAFETY: Publish zero even on initialization failure.
    unsafe {
        *dest_len = 0;
    }
    let codec = Codec::compress(level);
    // SAFETY: The checked caller ranges remain live throughout the session.
    let outcome = match unsafe { run(codec, source, len, dest, capacity) } {
        Ok(result) => result,
        Err(rc) => return rc,
    };
    // SAFETY: The result slot is writable by the caller's contract.
    unsafe {
        *dest_len = outcome.written;
    }
    outcome.status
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
    // SAFETY: The private adapter accepts the same caller ranges.
    unsafe { encode_long(dest, dest_len, source, len, level) }
}

// SAFETY: Requires the storage contract of compress2.
unsafe fn encode_long(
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
        let rc = encode(dest, &mut got, source, len as usize, level);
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
    unsafe { encode(dest, dest_len, source, len, -1) }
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
    unsafe { encode_long(dest, dest_len, source, len, -1) }
}
