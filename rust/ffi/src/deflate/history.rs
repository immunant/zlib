//! Borrowing and copying callback-owned encoder buffers.
use super::*;
use core::slice;
use zlib_core::deflate::history::History;

// SAFETY: Caller holds the only borrow of a successfully initialized
// encoder. The buffers are distinct allocations from the stream and state.
// Reset initialized head. high_water records initialized window bytes and
// min(high_water, width) initialized previous-position entries.
pub(super) unsafe fn history(state: &mut State, incoming: usize) -> (&mut Encoder, History<'_>) {
    let width = state.w_size as usize;
    let e = &mut state.encoder;
    let old = e.high_water as usize;
    let end = (e.strstart + e.lookahead) as usize;
    let high = (end + incoming.min(width * 2) + 258)
        .min(width * 2)
        .max(old);
    // SAFETY: Both new ranges are bounded by the original allocations.
    // Initialize before forming typed references, even for hash slots
    // that C leaves unused. An existing live prefix is never overwritten.
    unsafe {
        if high > old {
            state.window.add(old).write_bytes(0, high - old);
            let prev = old.min(width);
            state.prev.add(prev).write_bytes(0, high.min(width) - prev);
            e.high_water = high as c_ulong;
        }
        let buffers = History {
            width,
            window: slice::from_raw_parts_mut(state.window, high),
            prev: slice::from_raw_parts_mut(state.prev, high.min(width)),
            head: slice::from_raw_parts_mut(state.head, e.hash_size as usize),
        };
        (e, buffers)
    }
}

// SAFETY: Unique zlib.h export. The dictionary must be readable for len
// bytes and separate from the stream and its private allocations.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateSetDictionary(
    s: *mut Stream,
    dictionary: *const u8,
    len: c_uint,
) -> c_int {
    // SAFETY: The caller lends an initialized stream or null.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    let wrap = state.wrap;
    if dictionary.is_null()
        || wrap == 2
        || (wrap == 1 && state.status != INIT)
        || state.encoder.lookahead != 0
    {
        return STREAM_ERROR;
    }
    let keep = len.min(state.w_size) as usize;
    // SAFETY: The non-null buffer contains the entire dictionary. Its
    // retained suffix is at most 32768 bytes. History and input do not
    // alias. The public input cursors remain unchanged by this operation.
    unsafe {
        if wrap == 1 {
            (*s).adler = crate::adler32((*s).adler, dictionary, len);
        }
        let data = slice::from_raw_parts(dictionary.wrapping_add(len as usize - keep), keep);
        let (e, mut h) = history(state, keep);
        e.dictionary(&mut h, data, wrap == 0);
        (*s).total_in = (*s).total_in.wrapping_add(keep as c_ulong);
    }
    OK
}

// SAFETY: Unique zlib.h export. The optional outputs are writable for
// the retained dictionary and its length, outside the private allocations.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateGetDictionary(
    s: *mut Stream,
    dictionary: *mut u8,
    len: *mut c_uint,
) -> c_int {
    // SAFETY: The caller lends an initialized stream or null.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    let end = state.encoder.strstart + state.encoder.lookahead;
    let keep = end.min(state.w_size);
    // SAFETY: History through end has been initialized by the encoder.
    // The destination has room for the retained suffix by contract.
    unsafe {
        if keep != 0 && !dictionary.is_null() {
            ptr::copy_nonoverlapping(
                state.window.add((end - keep) as usize),
                dictionary,
                keep as usize,
            );
        }
        if !len.is_null() {
            *len = keep;
        }
    }
    OK
}

// SAFETY: Unique zlib.h export. The caller provides distinct writable
// destination storage and a live, exclusively borrowed source stream.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateCopy(dest: *mut Stream, source: *mut Stream) -> c_int {
    // SAFETY: Validate the source before accessing private buffers.
    let Some(state) = (unsafe { checked(source) }) else {
        return STREAM_ERROR;
    };
    if dest.is_null() || dest == source {
        return STREAM_ERROR;
    }
    // SAFETY: Raw copies preserve uninitialized public fields and padding.
    // The source owns its allocations throughout. On failure release only
    // buffers acquired for dest. Relative symbol and pending offsets need
    // no adjustment. The header pointer is shared as in the C API.
    unsafe {
        ptr::copy_nonoverlapping(source, dest, 1);
        let p = allocate(dest, 1, size_of::<State>() as c_uint).cast::<State>();
        if p.is_null() {
            return MEM_ERROR;
        }
        (*dest).state = p.cast();
        ptr::copy_nonoverlapping(state, p, 1);
        (*p).owner = dest;
        if !allocate_buffers(dest, p) {
            deflateEnd(dest);
            return MEM_ERROR;
        }
        let high = state.encoder.high_water as usize;
        ptr::copy_nonoverlapping(state.window, (*p).window, high);
        ptr::copy_nonoverlapping(state.prev, (*p).prev, high.min(state.w_size as usize));
        ptr::copy_nonoverlapping(state.head, (*p).head, state.encoder.hash_size as usize);
        let start = state.pending_out;
        ptr::copy_nonoverlapping(
            state.pending_buf.add(start),
            (*p).pending_buf.add(start),
            state.pending as usize,
        );
        let sym = state.encoder.sym_offset;
        ptr::copy_nonoverlapping(
            state.pending_buf.add(sym),
            (*p).pending_buf.add(sym),
            state.encoder.sym_next as usize,
        );
    }
    OK
}
