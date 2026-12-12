//! Borrowing and copying callback-owned encoder buffers.
use super::*;
use core::slice;
use zlib_core::deflate::history::History;

pub(super) struct Regions {
    width: usize,
    window: *mut u8,
    prev: *mut u16,
    head: *mut u16,
}

impl Storage for Regions {
    fn history(&mut self, e: &mut Encoder, incoming: usize) -> History<'_> {
        // SAFETY: Only the attached driver has access to these regions.
        unsafe { self.borrow(e, incoming) }
    }
}

impl Regions {
    // SAFETY: Use only with the originating encoder during its exclusive borrow.
    pub(super) unsafe fn new(state: &State) -> Self {
        Self {
            width: state.control.w_size as usize,
            window: state.window,
            prev: state.prev,
            head: state.head,
        }
    }

    // SAFETY: Caller lends all three allocations exclusively for this lifetime.
    unsafe fn borrow<'a>(&self, e: &mut Encoder, incoming: usize) -> History<'a> {
        let width = self.width;
        let old = e.high_water as usize;
        let high = e.history_prefix(width, incoming);
        // SAFETY: Both new ranges are bounded by the original allocations.
        // Initialize before forming typed references, even for hash slots
        // that C leaves unused. An existing live prefix is never overwritten.
        unsafe {
            if high > old {
                self.window.add(old).write_bytes(0, high - old);
                let prev = old.min(width);
                self.prev.add(prev).write_bytes(0, high.min(width) - prev);
                e.high_water = high as c_ulong;
            }
            History {
                width,
                window: slice::from_raw_parts_mut(self.window, high),
                prev: slice::from_raw_parts_mut(self.prev, high.min(width)),
                head: slice::from_raw_parts_mut(self.head, e.hash_size as usize),
            }
        }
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
    if dictionary.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: The complete dictionary is readable and separate from the
    // stream. Both the history and its attached encoder are exclusive.
    unsafe {
        let regions = Regions::new(state);
        let bytes = Bytes::new(dictionary, len);
        match state
            .control
            .set_dictionary(&mut state.encoder, regions, &bytes, (*s).adler)
        {
            Ok((check, used)) => {
                (*s).adler = check;
                (*s).total_in = (*s).total_in.wrapping_add(used as c_ulong);
                OK
            }
            Err(rc) => rc,
        }
    }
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
    let range = state.control.dictionary(&state.encoder);
    let keep = range.len();
    // SAFETY: History through end has been initialized by the encoder.
    // The destination has room for the retained suffix by contract.
    unsafe {
        if keep != 0 && !dictionary.is_null() {
            ptr::copy_nonoverlapping(state.window.add(range.start), dictionary, keep);
        }
        if !len.is_null() {
            *len = keep as u32;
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
        create_state(dest, |p: *mut State| {
            ptr::copy_nonoverlapping(state, p, 1);
            (*p).owner = dest;
            if let Err(rc) = allocate_buffers(dest, p, true) {
                return rc;
            }
            let high = state.encoder.high_water as usize;
            ptr::copy_nonoverlapping(state.window, (*p).window, high);
            ptr::copy_nonoverlapping(
                state.prev,
                (*p).prev,
                high.min(state.control.w_size as usize),
            );
            ptr::copy_nonoverlapping(state.head, (*p).head, state.encoder.hash_size as usize);
            if state.control.initialized != 0 {
                ptr::copy_nonoverlapping(
                    state.pending_buf,
                    (*p).pending_buf,
                    state.control.initialized as usize,
                );
            }
            OK
        })
    }
}
