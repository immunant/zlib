//! zlib.h encoder lifecycle and caller-controlled storage.
use crate::stream::*;
use core::ffi::{CStr, c_char, c_int, c_uint, c_ulong};
use core::ptr;
use zlib_core::deflate::{Config, Encoder, bound, tight_bound};

use zlib_core::deflate::driver::*;

// Preserve the allocator-visible size of deflate_state. The old method,
// mask and alignment slots no longer carry duplicate configuration.
#[repr(C)]
struct State {
    owner: *mut Stream,
    pending_buf: *mut u8,
    header: *mut GzHeader,
    window: *mut u8,
    prev: *mut u16,
    head: *mut u16,
    control: Control,
    _reserved: [u8; 8 + 2 * (size_of::<usize>() - size_of::<c_ulong>())],
    encoder: Encoder,
}

// SAFETY: Caller lends an initialized stream or null. A non-null state
// must be a live encoder allocation exclusively borrowed for this lifetime.
unsafe fn checked<'a>(s: *mut Stream) -> Option<&'a mut State> {
    // SAFETY: Check stream, owner and allowed C status values before
    // borrowing any private buffers. Do not read other public fields.
    unsafe {
        if s.is_null() || (*s).zalloc.is_none() || (*s).zfree.is_none() {
            return None;
        }
        let p = (*s).state.cast::<State>();
        if p.is_null() || (*p).owner != s || !valid_status((*p).control.status) {
            return None;
        }
        // Use the current caller borrow when accessing the embedded stream.
        (*p).owner = s;
        Some(&mut *p)
    }
}

// SAFETY: A fully allocated state has a writable owner and hash_size
// exclusive head entries. A full reset initializes the entire hash table.
unsafe fn reset(state: &mut State, keep: bool) {
    // SAFETY: The head allocation accepts hash_size writes. The owner
    // is disjoint from the state and receives the reset results.
    unsafe {
        let result = state
            .control
            .reset(&mut state.encoder, keep, |n| state.head.write_bytes(0, n));
        publish_reset(state.owner, result);
    }
}

// SAFETY: Unique zlib.h export. The caller supplies a writable stream with
// initialized allocator fields and a readable first version byte or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateInit_(
    s: *mut Stream,
    level: c_int,
    version: *const c_char,
    size: c_int,
) -> c_int {
    // SAFETY: A non-null version is readable. Forward the default options
    // to the same private initialization path after ABI validation.
    unsafe {
        if !compatible(version, size) {
            return VERSION_ERROR;
        }
        start(s, level, 8, 15, 8, 0)
    }
}

// SAFETY: Unique zlib.h export. Allocator callbacks must provide disjoint,
// sufficiently aligned storage or null. Version and stream may be null.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateInit2_(
    s: *mut Stream,
    level: c_int,
    method: c_int,
    bits: c_int,
    memory: c_int,
    strategy: c_int,
    version: *const c_char,
    size: c_int,
) -> c_int {
    // SAFETY: A non-null version has at least one readable byte.
    if !unsafe { compatible(version, size) } {
        return VERSION_ERROR;
    }

    // SAFETY: Forward the validated ABI arguments and their original ranges.
    unsafe { start(s, level, method, bits, memory, strategy) }
}

// SAFETY: Requires the same stream and storage contract as deflateInit2_.
pub(crate) unsafe fn start(
    s: *mut Stream,
    level: c_int,
    method: c_int,
    bits: c_int,
    memory: c_int,
    strategy: c_int,
) -> c_int {
    if s.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: Only allocator fields need to be initialized before init.
    unsafe { initialize(s) };
    let Some(config) = Config::new(level, method, bits, memory, strategy) else {
        return STREAM_ERROR;
    };
    // SAFETY: Zero is valid for every scalar and pointer field. The
    // record is attached before buffer callbacks inspect the stream.
    unsafe {
        create_state(s, |p: *mut State| {
            (*p).owner = s;
            (*p).control.configure(&mut (*p).encoder, &config);
            if let Err(rc) = allocate_buffers(s, p, false) {
                return rc;
            }
            reset(&mut *p, false);
            OK
        })
    }
}

// SAFETY: Unique zlib.h export. Caller lends an initialized stream or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateResetKeep(s: *mut Stream) -> c_int {
    // SAFETY: The validated state and buffers are exclusive through reset.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        reset(state, true);
    }
    OK
}

// SAFETY: Unique zlib.h export. Caller lends an initialized stream or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateReset(s: *mut Stream) -> c_int {
    // SAFETY: Forward the validated ABI arguments and their original ranges.
    unsafe { restart(s) }
}

// SAFETY: Requires the same stream and storage contract as deflateReset.
pub(crate) unsafe fn restart(s: *mut Stream) -> c_int {
    // SAFETY: The validated state and buffers are exclusive through reset.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        reset(state, false);
    }
    OK
}

// SAFETY: Unique zlib.h export. Caller transfers all outstanding encoder
// allocations to the original zfree callback. Also handles partial init.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateEnd(s: *mut Stream) -> c_int {
    // SAFETY: Forward the validated ABI arguments and their original ranges.
    unsafe { end(s) }
}

// SAFETY: Requires the same stream and storage contract as deflateEnd.
pub(crate) unsafe fn end(s: *mut Stream) -> c_int {
    // SAFETY: Check before detaching, then release each live buffer once.
    // End the state borrow before releasing the state itself.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        let rc = state.control.end_status();
        free_buffers(s, state);
        release(s, (*s).state);
        (*s).state = ptr::null_mut();
        rc
    }
}

// SAFETY: Unique zlib.h export. Caller retains the header, any strings
// and extra bytes while registered for compression and bound queries.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateSetHeader(s: *mut Stream, h: *mut GzHeader) -> c_int {
    // SAFETY: Caller lends the stream exclusively. No header read yet.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    if !state.control.header() {
        return STREAM_ERROR;
    }
    state.header = h;
    OK
}

// SAFETY: Unique zlib.h export. Caller lends the stream exclusively.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateTune(
    s: *mut Stream,
    good: c_int,
    lazy: c_int,
    nice: c_int,
    chain: c_int,
) -> c_int {
    // SAFETY: The stream is initialized or null.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    state.encoder.tune(good, lazy, nice, chain);
    OK
}

// SAFETY: Unique zlib.h export. Non-null output pointers are writable.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflatePending(
    s: *mut Stream,
    pending: *mut c_uint,
    bits: *mut c_int,
) -> c_int {
    // SAFETY: The stream is initialized or null and outputs are outside
    // its private state. Pending is bounded by the uInt buffer capacity.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        if !bits.is_null() {
            *bits = state.encoder.bi_valid;
        }
        if !pending.is_null() {
            *pending = state.control.pending as c_uint;
        }
    }
    OK
}

// SAFETY: Unique zlib.h export. A non-null bits pointer is writable.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateUsed(s: *mut Stream, bits: *mut c_int) -> c_int {
    // SAFETY: Caller lends the stream and writable result storage.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        if !bits.is_null() {
            *bits = state.encoder.bi_used;
        }
    }
    OK
}

// SAFETY: Unique zlib.h export. The stream may be null. Any registered
// gzip header has readable fields and NUL-terminated non-null strings.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateBound_z(s: *mut Stream, len: usize) -> usize {
    // SAFETY: The private adapter accepts the same caller ranges.
    unsafe { stream_bound(s, len) }
}

// SAFETY: Requires the storage contract of deflateBound_z.
unsafe fn stream_bound(s: *mut Stream, len: usize) -> usize {
    // SAFETY: The caller lends the stream and its live registered header.
    let Some(state) = (unsafe { checked(s) }) else {
        return bound(len, None, 0);
    };
    let e = &state.encoder;
    let wrapper = e.wrapper_size(state.control.wrap, || {
        let h = state.header;
        if h.is_null() {
            return (None, 0, 0, false);
        }
        // SAFETY: Read only present fields, including string terminators.
        unsafe {
            let len = |p: *mut u8| {
                if p.is_null() {
                    0
                } else {
                    CStr::from_ptr(p.cast()).to_bytes_with_nul().len()
                }
            };
            (
                (!(*h).extra.is_null()).then(|| (*h).extra_len),
                len((*h).name),
                len((*h).comment),
                (*h).hcrc != 0,
            )
        }
    });
    bound(
        len,
        Some((state.control.w_bits, e.hash_bits, e.level)),
        wrapper,
    )
}

// SAFETY: Unique zlib.h export. Same stream contract as deflateBound_z.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateBound(s: *mut Stream, len: c_ulong) -> c_ulong {
    // SAFETY: The caller lends the stream through this query.
    c_ulong::try_from(unsafe { stream_bound(s, len as usize) }).unwrap_or(c_ulong::MAX)
}

// SAFETY: Unique zlib.h export with the size_t signature and no pointers.
#[unsafe(no_mangle)]
pub extern "C" fn compressBound_z(len: usize) -> usize {
    tight_bound(len, 6)
}

// SAFETY: Unique zlib.h export with the unsigned long signature.
#[unsafe(no_mangle)]
pub extern "C" fn compressBound(len: c_ulong) -> c_ulong {
    c_ulong::try_from(tight_bound(len as usize, 6)).unwrap_or(c_ulong::MAX)
}

// SAFETY: The stream owns all non-null buffers, including partial init.
unsafe fn free_buffers(s: *mut Stream, state: &State) {
    // SAFETY: Release each distinct allocation once via its original owner.
    unsafe {
        release_all(
            [
                state.window.cast::<core::ffi::c_void>(),
                state.prev.cast(),
                state.head.cast(),
                state.pending_buf.cast(),
            ]
            .map(ptr::NonNull::new),
            |address| release(s, address.as_ptr()),
        );
    }
}

// SAFETY: Called with a newly allocated, configured State. Its buffer
// fields are either null or copied from the source during deflateCopy.
// Overwrite all four before testing for failure so cleanup owns only new
// buffers. Each callback may fail independently.
unsafe fn allocate_buffers(s: *mut Stream, p: *mut State, copy: bool) -> Result<(), i32> {
    // SAFETY: Configuration bounds all four requests. Core attaches every
    // new address before reporting failure and releasing the live subset.
    unsafe {
        reserve(
            (*p).encoder.buffer_sizes((*p).control.w_size),
            copy,
            |n, size| ptr::NonNull::new(allocate(s, n, size)),
            |regions| {
                let [window, prev, head, pending] =
                    regions.map(|r| r.map_or(ptr::null_mut(), ptr::NonNull::as_ptr));
                (*p).window = window.cast();
                (*p).prev = prev.cast();
                (*p).head = head.cast();
                (*p).pending_buf = pending.cast();
            },
            |status, code| {
                (*p).control.status = status;
                (*s).msg = message(code).as_ptr();
            },
            |address| release(s, address.as_ptr()),
        )
    }
}

mod history;
mod one_shot;
mod stream;
pub(crate) use stream::step;

// SAFETY: Requires exclusive access to the stream's live pending buffer.
// Only previously uninitialized bytes within the allocation are zeroed.
unsafe fn extend_overlay(state: &mut State, needed: usize) -> usize {
    let old = state.control.initialized as usize;
    let len = old.max(needed.min(state.control.pending_buf_size as usize));
    if len > old {
        // SAFETY: The prefix grows monotonically up to the allocation size.
        unsafe {
            state.pending_buf.add(old).write_bytes(0, len - old);
        }
        state.control.initialized = len as c_ulong;
    }
    len
}

// SAFETY: Unique zlib.h export. The caller lends an initialized stream or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflatePrime(s: *mut Stream, bits: c_int, value: c_int) -> c_int {
    // SAFETY: Check ownership before accessing the encoder.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    let start = state.control.pending as usize;
    let mut bytes = [0; 2];
    let n = match state
        .control
        .prime(&mut state.encoder, bits, value, &mut bytes)
    {
        Ok(n) => n,
        Err(rc) => return rc,
    };
    // SAFETY: The capacity check covers the newly exposed bytes, even
    // for a nonzero output cursor. C writes relative to the buffer base.
    unsafe {
        extend_overlay(state, state.control.pending_out + start + n);
        ptr::copy_nonoverlapping(bytes.as_ptr(), state.pending_buf.add(start), n);
    }
    OK
}

// SAFETY: Unique zlib.h export. When changing algorithms, the caller
// supplies valid input and output as for deflate with Z_BLOCK.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateParams(s: *mut Stream, level: c_int, strategy: c_int) -> c_int {
    // SAFETY: Forward the validated ABI arguments and their original ranges.
    unsafe { params(s, level, strategy) }
}

// SAFETY: Requires the same stream and storage contract as deflateParams.
pub(crate) unsafe fn params(s: *mut Stream, level: c_int, strategy: c_int) -> c_int {
    // SAFETY: Validate ownership before examining the previous settings.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    let request = state
        .encoder
        .parameters(state.control.last_flush, level, strategy);
    // SAFETY: No state borrow spans a flush. Revalidate ownership before
    // lending the hash tables, and read avail_in only after a stream call.
    unsafe {
        change(
            request,
            strategy,
            |flush| step(s, flush),
            |flushed| {
                let state = checked(s)?;
                let regions = history::Regions::new(state);
                let available = if flushed { (*s).avail_in } else { 0 };
                Some((&mut state.encoder, regions, available))
            },
        )
    }
}
