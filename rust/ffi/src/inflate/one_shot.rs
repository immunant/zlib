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
    if source_len.is_null() || dest_len.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: Both length pointers were checked and are readable by contract.
    let (mut len, mut left) = unsafe { (*source_len, *dest_len) };
    if (len != 0 && source.is_null()) || (left != 0 && dest.is_null()) {
        return STREAM_ERROR;
    }
    let mut stream = Stream {
        next_in: source,
        ..Stream::default()
    };
    let s = &raw mut stream;
    // SAFETY: The local stream has initialized allocator fields and a
    // stable address until inflateEnd. The version and size match our ABI.
    let rc = unsafe { inflateInit_(s, crate::zlibVersion(), size_of::<Stream>() as c_int) };
    if rc != OK {
        return rc;
    }
    let mut dummy = 0u8;
    stream.next_out = if dest.is_null() { &raw mut dummy } else { dest };
    let max = (c_uint::MAX as usize).min(isize::MAX as usize);
    let err = loop {
        if stream.avail_out == 0 {
            stream.avail_out = left.min(max) as c_uint;
            left -= stream.avail_out as usize;
        }
        if stream.avail_in == 0 {
            stream.avail_in = len.min(max) as c_uint;
            len -= stream.avail_in as usize;
        }
        // SAFETY: Each call receives bounded portions of the caller buffers.
        // With a null destination the dummy byte has zero writable capacity.
        let rc = unsafe { inflate(s, 0) };
        if rc != OK {
            break rc;
        }
    };
    len += stream.avail_in as usize;
    left += stream.avail_out as usize;
    // SAFETY: Lengths are writable and the stream owns its allocations.
    // Update counts in C order, including on failure.
    unsafe {
        *source_len = (*source_len).wrapping_sub(len);
        *dest_len = (*dest_len).wrapping_sub(left);
        inflateEnd(s);
    }
    match err {
        1 => OK,
        2 => DATA_ERROR,
        -5 if len == 0 => DATA_ERROR,
        _ => err,
    }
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
    if source_len.is_null() || dest_len.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: Lengths were checked. Inputs are widened to size_t, and
    // returned counts never exceed the caller's original capacities.
    unsafe {
        let mut got = *dest_len as usize;
        let mut used = *source_len as usize;
        let rc = uncompress2_z(dest, &mut got, source, &mut used);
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
    unsafe { uncompress2_z(dest, dest_len, source, &mut source_len) }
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
    unsafe { uncompress2(dest, dest_len, source, &mut source_len) }
}
