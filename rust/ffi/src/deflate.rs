//! zlib.h encoder lifecycle and caller-controlled storage.
use crate::stream::*;
use core::ffi::{CStr, c_char, c_int, c_uint, c_ulong};
use core::ptr;
use zlib_core::deflate::{Config, Encoder, bound, tight_bound};

const INIT: i32 = 42;
const GZIP: i32 = 57;
const BUSY: i32 = 113;
const FINISH: i32 = 666;

// Match deflate_state through head, using a byte offset for pending_out.
// Encoder contains the remainder, starting at ins_h.
#[repr(C)]
struct State {
    owner: *mut Stream,
    status: i32,
    pending_buf: *mut u8,
    pending_buf_size: c_ulong,
    pending_out: usize,
    pending: c_ulong,
    wrap: i32,
    header: *mut GzHeader,
    gzindex: c_ulong,
    method: u8,
    last_flush: i32,
    w_size: u32,
    w_bits: u32,
    w_mask: u32,
    window: *mut u8,
    initialized: c_ulong,
    prev: *mut u16,
    head: *mut u16,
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
        if p.is_null()
            || (*p).owner != s
            || !matches!(
                (*p).status,
                INIT | GZIP | 69 | 73 | 91 | 103 | BUSY | FINISH
            )
        {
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
    state.pending = 0;
    state.pending_out = 0;
    state.wrap = state.wrap.abs();
    state.status = if state.wrap == 2 { GZIP } else { INIT };
    state.last_flush = -2;
    state.encoder.reset(keep);
    let s = state.owner;
    // SAFETY: The owner and head are separate allocations from the state.
    // Head may be uninitialized and is written without reading its contents.
    unsafe {
        (*s).total_in = 0;
        (*s).total_out = 0;
        (*s).msg = ptr::null();
        (*s).data_type = 2;
        (*s).adler = c_ulong::from(state.wrap != 2);
        if !keep {
            state.head.write_bytes(0, state.encoder.hash_size as usize);
        }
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
    // SAFETY: The same arguments are forwarded with the default options.
    unsafe { deflateInit2_(s, level, 8, 15, 8, 0, version, size) }
}

// SAFETY: Unique zlib.h export. Allocator callbacks must provide disjoint,
// sufficiently aligned storage or null. Version and stream may be null.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn deflateInit2_(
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
    if s.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: Only allocator fields need to be initialized before init.
    unsafe { initialize(s) };
    let Some(config) = Config::new(level, method, bits, memory, strategy) else {
        return STREAM_ERROR;
    };
    // SAFETY: All-zero is valid for the integer and pointer fields of
    // State. The callbacks receive the original factors, each product
    // fits uInt and all four allocations are attempted even after failure.
    unsafe {
        let p = allocate(s, 1, size_of::<State>() as c_uint).cast::<State>();
        if p.is_null() {
            return MEM_ERROR;
        }
        p.write_bytes(0, 1);
        (*s).state = p.cast();
        (*p).owner = s;
        (*p).status = INIT;
        (*p).wrap = config.wrap;
        (*p).method = 8;
        (*p).w_bits = config.width;
        let width = 1 << config.width;
        (*p).w_size = width;
        (*p).w_mask = width - 1;
        (*p).encoder.configure(&config);
        (*p).pending_buf_size = ((*p).encoder.lit_bufsize * 4).into();
        if !allocate_buffers(s, p) {
            (*p).status = FINISH;
            (*s).msg = crate::zError(MEM_ERROR);
            deflateEnd(s);
            return MEM_ERROR;
        }
        reset(&mut *p, false);
    }
    OK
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
pub(crate) unsafe extern "C" fn deflateReset(s: *mut Stream) -> c_int {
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
pub(crate) unsafe extern "C" fn deflateEnd(s: *mut Stream) -> c_int {
    // SAFETY: Check before detaching, then release each live buffer once.
    // End the state borrow before releasing the state itself.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        let busy = state.status == BUSY;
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
        release(s, (*s).state);
        (*s).state = ptr::null_mut();
        if busy { DATA_ERROR } else { OK }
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
    if state.wrap != 2 {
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
    let e = &mut state.encoder;
    e.good_match = good as u32;
    e.max_lazy_match = lazy as u32;
    e.nice_match = nice;
    e.max_chain_length = chain as u32;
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
            *pending = state.pending as c_uint;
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
    // SAFETY: The caller lends the stream and its live registered header.
    let Some(state) = (unsafe { checked(s) }) else {
        return bound(len, None, 0);
    };
    let e = &state.encoder;
    let wrapper = match state.wrap.abs() {
        0 => 0,
        1 => {
            if e.strstart != 0 {
                10
            } else {
                6
            }
        }
        _ => {
            let h = state.header;
            let mut size = 18usize;
            if !h.is_null() {
                // SAFETY: Read only the fields used by deflateBound. Name
                // and comment are terminated strings by the header contract.
                unsafe {
                    if !(*h).extra.is_null() {
                        size = size.wrapping_add((*h).extra_len.wrapping_add(2) as usize);
                    }
                    for string in [(*h).name, (*h).comment] {
                        if !string.is_null() {
                            size = size.wrapping_add(
                                CStr::from_ptr(string.cast()).to_bytes_with_nul().len(),
                            );
                        }
                    }
                    if (*h).hcrc != 0 {
                        size = size.wrapping_add(2);
                    }
                }
            }
            size
        }
    };
    bound(len, Some((state.w_bits, e.hash_bits, e.level)), wrapper)
}

// SAFETY: Unique zlib.h export. Same stream contract as deflateBound_z.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflateBound(s: *mut Stream, len: c_ulong) -> c_ulong {
    // SAFETY: The caller lends the stream through this query.
    c_ulong::try_from(unsafe { deflateBound_z(s, len as usize) }).unwrap_or(c_ulong::MAX)
}

// SAFETY: Unique zlib.h export with the size_t signature and no pointers.
#[unsafe(no_mangle)]
pub extern "C" fn compressBound_z(len: usize) -> usize {
    tight_bound(len, 6)
}

// SAFETY: Unique zlib.h export with the unsigned long signature.
#[unsafe(no_mangle)]
pub extern "C" fn compressBound(len: c_ulong) -> c_ulong {
    c_ulong::try_from(compressBound_z(len as usize)).unwrap_or(c_ulong::MAX)
}

// SAFETY: Called with a newly allocated, configured State. Its buffer
// fields are either null or copied from the source during deflateCopy.
// Overwrite all four before testing for failure so cleanup owns only new
// buffers. Each callback may fail independently.
unsafe fn allocate_buffers(s: *mut Stream, p: *mut State) -> bool {
    // SAFETY: Init or copy has supplied valid configuration sizes and a
    // live allocator. None of the products exceed uInt.
    unsafe {
        let regions = acquire((*p).encoder.buffer_sizes((*p).w_size), |n, size| {
            ptr::NonNull::new(allocate(s, n, size))
        });
        let [window, prev, head, pending] =
            regions.map(|r| r.map_or(ptr::null_mut(), ptr::NonNull::as_ptr));
        (*p).window = window.cast();
        (*p).prev = prev.cast();
        (*p).head = head.cast();
        (*p).pending_buf = pending.cast();
        regions.iter().all(Option::is_some)
    }
}

mod history;
mod one_shot;
mod stream;
pub(crate) use stream::deflate;

// SAFETY: Requires exclusive access to the stream's live pending buffer.
// Only previously uninitialized bytes within the allocation are zeroed.
unsafe fn extend_overlay(state: &mut State, needed: usize) -> usize {
    let old = state.initialized as usize;
    let len = old.max(needed.min(state.pending_buf_size as usize));
    if len > old {
        // SAFETY: The prefix grows monotonically up to the allocation size.
        unsafe {
            state.pending_buf.add(old).write_bytes(0, len - old);
        }
        state.initialized = len as c_ulong;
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
    let start = state.pending as usize;
    let e = &mut state.encoder;
    if !(0..=16).contains(&bits)
        || state.pending_out + 2 > e.sym_offset
        || state.pending_out + start + (e.bi_valid + bits) as usize / 8
            > state.pending_buf_size as usize
    {
        return -5;
    }
    let mut bytes = [0; 2];
    let n = e.prime(&mut bytes, bits as u16, value as u16);
    // SAFETY: The capacity check covers the newly exposed bytes, even
    // for a nonzero output cursor. C writes relative to the buffer base.
    unsafe {
        extend_overlay(state, state.pending_out + start + n);
        ptr::copy_nonoverlapping(bytes.as_ptr(), state.pending_buf.add(start), n);
    }
    state.pending += n as c_ulong;
    OK
}

// SAFETY: Unique zlib.h export. When changing algorithms, the caller
// supplies valid input and output as for deflate with Z_BLOCK.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn deflateParams(
    s: *mut Stream,
    level: c_int,
    strategy: c_int,
) -> c_int {
    // SAFETY: Validate ownership before examining the previous settings.
    let Some(mut state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    let level = if level == -1 { 6 } else { level };
    if !(0..=9).contains(&level) || !(0..=4).contains(&strategy) {
        return STREAM_ERROR;
    }
    if state.last_flush != -2 && state.encoder.changes_algorithm(level, strategy) {
        // SAFETY: End the private borrow before flushing and reacquire
        // it afterwards. The caller retains the stream throughout.
        unsafe {
            if stream::deflate(s, 5) == STREAM_ERROR {
                return STREAM_ERROR;
            }
            let Some(after) = checked(s) else {
                return STREAM_ERROR;
            };
            state = after;
            let e = &state.encoder;
            if (*s).avail_in != 0
                || (e.strstart + e.lookahead) as core::ffi::c_long != e.block_start
            {
                return -5;
            }
        }
    }
    if state.encoder.level != level {
        if state.encoder.level == 0 && state.encoder.matches != 0 {
            // SAFETY: Borrow the initialized prefixes and the full hash
            // table held by this stream to apply deferred window slides.
            let (e, mut h) = unsafe { history::history(state, 0) };
            if e.matches == 1 {
                h.slide_hash();
                e.slid = 1;
            } else {
                h.head.fill(0);
                e.slid = 0;
            }
            e.matches = 0;
        }
        state.encoder.set_level(level);
    }
    state.encoder.strategy = strategy;
    OK
}
