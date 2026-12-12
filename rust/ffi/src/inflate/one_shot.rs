//! One-shot decompression adapted from uncompr.c.
use super::*;

// SAFETY: Unique zlib.h export. Non-null lengths point to initialized,
// writable size_t values. Source and destination cover the advertised
// byte counts and the caller preserves unread input during decoding.
#[unsafe(no_mangle)]
unsafe extern "C" fn uncompress2_z(
    dest: *mut u8,
    dest_len: *mut usize,
    source: *const u8,
    source_len: *mut usize,
) -> c_int {
    // SAFETY: The private adapter accepts the same caller ranges.
    unsafe { decode(dest, dest_len, source, source_len) }
}

// SAFETY: Requires the storage contract of uncompress2_z.
unsafe fn decode(
    dest: *mut u8,
    dest_len: *mut usize,
    source: *const u8,
    source_len: *mut usize,
) -> c_int {
    if source_len.is_null() || dest_len.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: Both length pointers were checked and are readable by contract.
    let (len, left) = unsafe { (*source_len, *dest_len) };
    if (len != 0 && source.is_null()) || (left != 0 && dest.is_null()) {
        return STREAM_ERROR;
    }
    let mut dummy = 0;
    let dest = if dest.is_null() { &raw mut dummy } else { dest };
    let codec = Codec::uncompress();
    // SAFETY: The checked caller ranges remain live throughout the session.
    let outcome = match unsafe { run(codec, source, len, dest, left) } {
        Ok(result) => result,
        Err(rc) => return rc,
    };
    // SAFETY: Publish in C order, including when length slots coincide.
    unsafe {
        *source_len = outcome.read;
        *dest_len = (*dest_len).wrapping_sub(left - outcome.written);
    }
    outcome.status
}

// SAFETY: Unique zlib.h export. Same buffer contract as uncompress2_z,
// with writable unsigned long lengths instead of size_t.
#[unsafe(no_mangle)]
unsafe extern "C" fn uncompress2(
    dest: *mut u8,
    dest_len: *mut c_ulong,
    source: *const u8,
    source_len: *mut c_ulong,
) -> c_int {
    // SAFETY: The private adapter accepts the same caller ranges.
    unsafe { decode_long(dest, dest_len, source, source_len) }
}

// SAFETY: Requires the storage contract of uncompress2.
unsafe fn decode_long(
    dest: *mut u8,
    dest_len: *mut c_ulong,
    source: *const u8,
    source_len: *mut c_ulong,
) -> c_int {
    if source_len.is_null() || dest_len.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: Lengths were checked. Inputs are widened to size_t, and
    // returned counts never exceed the caller's original capacities.
    unsafe {
        let mut got = *dest_len as usize;
        let mut used = *source_len as usize;
        let rc = decode(dest, &mut got, source, &mut used);
        *source_len = used as c_ulong;
        *dest_len = got as c_ulong;
        rc
    }
}

// SAFETY: Unique zlib.h export. Caller supplies the uncompress2_z buffers.
#[unsafe(no_mangle)]
unsafe extern "C" fn uncompress_z(
    dest: *mut u8,
    dest_len: *mut usize,
    source: *const u8,
    mut source_len: usize,
) -> c_int {
    // SAFETY: The local input length is writable for the call.
    unsafe { decode(dest, dest_len, source, &mut source_len) }
}

// SAFETY: Unique zlib.h export. Caller supplies the uncompress2 buffers.
#[unsafe(no_mangle)]
unsafe extern "C" fn uncompress(
    dest: *mut u8,
    dest_len: *mut c_ulong,
    source: *const u8,
    mut source_len: c_ulong,
) -> c_int {
    // SAFETY: The local input length is writable for the call.
    unsafe { decode_long(dest, dest_len, source, &mut source_len) }
}
