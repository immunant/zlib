//! C entry points adapted from inflate.c. A non-null stream must be a
//! writable z_stream, with exclusive access to its opaque state during a
//! call. Only the allocator fields must be initialized before init.
use crate::stream::*;
use core::ffi::{c_char, c_int, c_long, c_uint, c_ulong};
use core::ptr;
use zlib_core::inflate::{Inflate, Mode, window_config};

// The three foreign pointers are kept outside the safe decoder. Together
// these fields reproduce the size and alignment charged by inflate.c.
#[repr(C)]
struct State {
    owner: *mut Stream,
    decoder: Inflate,
    header: *mut GzHeader,
    window: *mut u8,
}

// SAFETY: The caller provides a null pointer or a stream with initialized
// allocator and state fields. Non-null state must be a live zlib allocation.
// The caller lends the internal state exclusively for the returned lifetime.
unsafe fn checked<'a>(s: *mut Stream) -> Option<&'a mut State> {
    // SAFETY: Check required fields before accessing the allocation. Check
    // the owner and integer discriminant before forming a typed reference.
    unsafe {
        if s.is_null() || (*s).zalloc.is_none() || (*s).zfree.is_none() {
            return None;
        }
        let p = (*s).state.cast::<State>();
        if p.is_null() || (*p).owner != s {
            return None;
        }
        let mode = ptr::addr_of!((*p).decoder.mode).cast::<u32>().read();
        if mode > Mode::Sync as u32 {
            return None;
        }
        // Refresh provenance when the stream is embedded in a reborrowed file.
        (*p).owner = s;
        Some(&mut *p)
    }
}

// SAFETY: The state is attached to its live, writable owner by init or checked.
unsafe fn reset(state: &mut State, keep: bool) {
    state.decoder.reset(keep);
    state.header = ptr::null_mut();
    let s = state.owner;
    // SAFETY: The stream and its separately allocated state are disjoint.
    unsafe {
        (*s).total_in = 0;
        (*s).total_out = 0;
        (*s).msg = ptr::null();
        (*s).data_type = 0;
        if state.decoder.wrap != 0 {
            (*s).adler = (state.decoder.wrap & 1) as c_ulong;
        }
    }
}

// SAFETY: Requires a checked or freshly allocated state. A live window
// belongs to this stream's allocator and may be released on size change.
unsafe fn configure(state: &mut State, bits: c_int) -> c_int {
    let Some((wrap, width)) = window_config(bits) else {
        return STREAM_ERROR;
    };
    if !state.window.is_null() && state.decoder.wbits != width {
        // SAFETY: The old window is no longer borrowed and released once.
        unsafe { release(state.owner, state.window.cast()) };
        state.window = ptr::null_mut();
    }
    state.decoder.wbits = width;
    state.decoder.wrap = wrap;
    // SAFETY: The stream is still attached and reset discards all history.
    unsafe { reset(state, false) };
    OK
}

// SAFETY: Unique inflateInit_ export. Requires the zlib.h initialization
// contract and a readable version byte when version is non-null.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateInit_(s: *mut Stream, version: *const c_char, size: c_int) -> c_int {
    // SAFETY: Forward unchanged arguments and the default window size.
    unsafe { inflateInit2_(s, 15, version, size) }
}

// SAFETY: Unique inflateInit2_ export. The caller provides the zlib.h
// initialization contract, including suitably aligned allocator storage.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn inflateInit2_(
    s: *mut Stream,
    bits: c_int,
    version: *const c_char,
    size: c_int,
) -> c_int {
    // SAFETY: The caller guarantees a readable first byte for non-null version.
    if !unsafe { compatible(version, size) } {
        return VERSION_ERROR;
    }
    if s.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: s is writable with initialized allocator fields. The callback
    // supplies an exclusive allocation for State or null. All-zero is valid
    // for its integers, raw pointers and Mode::Head. Attach before resetting
    // and undo attachment after freeing if the configuration is invalid.
    unsafe {
        initialize(s);
        let p = allocate(s, 1, size_of::<State>() as c_uint).cast::<State>();
        if p.is_null() {
            return MEM_ERROR;
        }
        p.write_bytes(0, 1);
        (*s).state = p.cast();
        (*p).owner = s;
        let rc = configure(&mut *p, bits);
        if rc != OK {
            release(s, p.cast());
            (*s).state = ptr::null_mut();
        }
        rc
    }
}

// SAFETY: Unique inflateResetKeep export. Requires an initialized stream or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateResetKeep(s: *mut Stream) -> c_int {
    // SAFETY: checked validates the owner and exclusive state before reset.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        reset(state, true);
    }
    OK
}

// SAFETY: Unique inflateReset export. Requires an initialized stream or null.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn inflateReset(s: *mut Stream) -> c_int {
    // SAFETY: checked validates the owner and exclusive state before reset.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        reset(state, false);
    }
    OK
}

// SAFETY: Unique inflateReset2 export. Requires an initialized stream or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateReset2(s: *mut Stream, bits: c_int) -> c_int {
    // SAFETY: checked verifies the stream and its window's allocator.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        configure(state, bits)
    }
}

// SAFETY: Unique inflateEnd export. The stream must still own its state.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn inflateEnd(s: *mut Stream) -> c_int {
    // SAFETY: Validate before taking ownership. Release the optional window
    // first, then state itself, leaving no live state pointer on the stream.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        let window = state.window;
        if !window.is_null() {
            release(s, window.cast());
        }
        release(s, (*s).state);
        (*s).state = ptr::null_mut();
    }
    OK
}

// SAFETY: Unique inflatePrime export. Requires an initialized stream or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflatePrime(s: *mut Stream, bits: c_int, value: c_int) -> c_int {
    // SAFETY: The stream contract grants exclusive access during this call.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    if state.decoder.prime(bits, value) {
        OK
    } else {
        STREAM_ERROR
    }
}

// SAFETY: Unique inflateValidate export. Requires an initialized stream or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateValidate(s: *mut Stream, check: c_int) -> c_int {
    // SAFETY: The stream contract grants exclusive access during this call.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    let wrap = &mut state.decoder.wrap;
    if check != 0 && *wrap != 0 {
        *wrap |= 4;
    } else {
        *wrap &= !4;
    }
    OK
}

// SAFETY: Unique inflateUndermine export for the default strict distance policy.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateUndermine(s: *mut Stream, _: c_int) -> c_int {
    // SAFETY: The stream contract grants exclusive access during this call.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    state.decoder.sane = 1;
    DATA_ERROR
}

// SAFETY: Unique inflateMark export. Requires an initialized stream or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateMark(s: *mut Stream) -> c_long {
    // SAFETY: The caller lends the stream for this query.
    unsafe { checked(s) }.map_or(-65536, |state| state.decoder.mark())
}

// SAFETY: Unique inflateCodesUsed export. Requires an initialized stream or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateCodesUsed(s: *mut Stream) -> c_ulong {
    // SAFETY: The caller lends the stream for this query.
    unsafe { checked(s) }.map_or(c_ulong::MAX, |state| state.decoder.next as c_ulong)
}

// SAFETY: Unique inflateSyncPoint export. Requires an initialized stream or null.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateSyncPoint(s: *mut Stream) -> c_int {
    // SAFETY: The caller lends the stream for this query.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    c_int::from(state.decoder.mode == Mode::Stored && state.decoder.bits == 0)
}

// SAFETY: Unique inflateGetHeader export. For gzip mode the caller must lend
// a writable gz_header through header processing or the next reset/end.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateGetHeader(s: *mut Stream, header: *mut GzHeader) -> c_int {
    // SAFETY: The caller lends the stream for this call.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    if state.decoder.wrap & 2 == 0 || header.is_null() {
        return STREAM_ERROR;
    }
    state.header = header;
    // SAFETY: Header is writable by contract. The other fields may be uninitialized.
    unsafe {
        (*header).done = 0;
    }
    OK
}

// SAFETY: The caller holds exclusive access to an initialized decoder.
// Its window, when present, is a separate allocation of 1 << wbits bytes.
unsafe fn update_window(state: &mut State, data: &[u8]) -> c_int {
    let size = 1u32 << state.decoder.wbits;
    if state.window.is_null() {
        // SAFETY: checked verified the allocator. The size is at most 32768.
        state.window = unsafe { allocate(state.owner, size, 1) }.cast();
        if state.window.is_null() {
            state.decoder.mode = Mode::Mem;
            return MEM_ERROR;
        }
    }
    // SAFETY: This allocation is exclusive, distinct from input, and may
    // contain uninitialized bytes beyond the live history prefix.
    let window = unsafe { core::slice::from_raw_parts_mut(state.window.cast(), size as usize) };
    state.decoder.append_history(window, data);
    OK
}

// SAFETY: Unique zlib.h export. The caller lends a stream and a readable
// dictionary of len bytes, disjoint from the private state and window.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateSetDictionary(
    s: *mut Stream,
    dictionary: *const u8,
    len: c_uint,
) -> c_int {
    // SAFETY: The caller lends the stream exclusively for this operation.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    if state.decoder.wrap != 0 && state.decoder.mode != Mode::Dict {
        return STREAM_ERROR;
    }
    if len != 0 && dictionary.is_null() {
        return STREAM_ERROR;
    }
    if state.decoder.mode == Mode::Dict {
        // SAFETY: The input contract is the same as for adler32.
        let id = unsafe { crate::adler32(1, dictionary, len) };
        if id != state.decoder.check {
            return DATA_ERROR;
        }
    }
    // Only the last window's worth of bytes can survive a large update.
    let keep = (len as usize).min(1 << state.decoder.wbits);
    let data = if keep == 0 {
        &[]
    } else {
        // SAFETY: The non-null caller buffer contains the entire suffix,
        // whose length is bounded by 32768 even on 32-bit targets.
        unsafe { core::slice::from_raw_parts(dictionary.wrapping_add(len as usize - keep), keep) }
    };
    // SAFETY: The checked stream owns its window and data does not alias it.
    let rc = unsafe { update_window(state, data) };
    if rc == OK {
        state.decoder.havedict = 1;
    }
    rc
}

// SAFETY: Unique zlib.h export. Non-null output pointers must be writable
// for the history and its length respectively, outside the private state.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateGetDictionary(
    s: *mut Stream,
    dictionary: *mut u8,
    len: *mut c_uint,
) -> c_int {
    // SAFETY: The caller lends the stream for this query.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    let have = state.decoder.whave as usize;
    if have != 0 && !dictionary.is_null() {
        let next = state.decoder.wnext as usize;
        // SAFETY: The valid prefix [0, have) is initialized, next <= have,
        // and the caller provides room for both disjoint pieces in order.
        unsafe {
            if next < have {
                ptr::copy_nonoverlapping(state.window.add(next), dictionary, have - next);
            }
            if next != 0 {
                ptr::copy_nonoverlapping(state.window, dictionary.add(have - next), next);
            }
        }
    }
    if !len.is_null() {
        // SAFETY: The non-null length pointer is writable by contract.
        unsafe {
            *len = state.decoder.whave;
        }
    }
    OK
}

// SAFETY: Unique inflateCopy export. The caller lends a source stream and
// distinct writable destination storage. The destination may be uninitialized.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateCopy(dest: *mut Stream, source: *mut Stream) -> c_int {
    // SAFETY: The source stream is exclusively lent for this operation.
    let Some(state) = (unsafe { checked(source) }) else {
        return STREAM_ERROR;
    };
    if dest.is_null() || dest == source {
        return STREAM_ERROR;
    }
    // SAFETY: The source owns its internal allocations. Its callbacks provide
    // disjoint aligned storage or null. Copy only initialized window bytes.
    // Raw stream copies preserve potentially uninitialized fields. The table
    // indices are relative to the decoder and need no pointer adjustment.
    unsafe {
        let copy = allocate(source, 1, size_of::<State>() as c_uint).cast::<State>();
        if copy.is_null() {
            return MEM_ERROR;
        }
        copy.write_bytes(0, 1);
        let mut window = ptr::null_mut();
        if !state.window.is_null() {
            window = allocate(source, 1 << state.decoder.wbits, 1).cast::<u8>();
            if window.is_null() {
                release(source, copy.cast());
                return MEM_ERROR;
            }
        }
        ptr::copy_nonoverlapping(source, dest, 1);
        ptr::copy_nonoverlapping(state, copy, 1);
        (*copy).owner = dest;
        if !window.is_null() {
            ptr::copy_nonoverlapping(state.window, window, state.decoder.whave as usize);
        }
        (*copy).window = window;
        (*dest).state = copy.cast();
    }
    OK
}

use zlib_core::inflate::decode::Header;

// SAFETY: inflateGetHeader borrows a writable C header with initialized
// buffer pointers and capacities for each non-null pointer. Optional fields
// are written individually because the rest may still be uninitialized.
unsafe fn put_header(h: *mut GzHeader, event: Header<'_>) {
    if h.is_null() {
        return;
    }
    // SAFETY: The caller lends this header and its separate writable buffers.
    // The copy stays within the advertised capacity and supplied input.
    unsafe {
        match event {
            Header::NotGzip => (*h).done = -1,
            Header::Text(v) => (*h).text = v,
            Header::Time(v) => (*h).time = v as c_ulong,
            Header::Os(v) => {
                (*h).xflags = (v & 255) as c_int;
                (*h).os = (v >> 8) as c_int;
            }
            Header::ExtraLength(v) => (*h).extra_len = v,
            Header::Absent(mode) => match mode {
                Mode::Extra => (*h).extra = ptr::null_mut(),
                Mode::Name => (*h).name = ptr::null_mut(),
                _ => (*h).comment = ptr::null_mut(),
            },
            Header::Field(mode, n, data) => {
                let (buf, index, max) = match mode {
                    Mode::Extra if !(*h).extra.is_null() => {
                        ((*h).extra, (*h).extra_len.wrapping_sub(n), (*h).extra_max)
                    }
                    Mode::Name if !(*h).name.is_null() => ((*h).name, n, (*h).name_max),
                    Mode::Comment if !(*h).comment.is_null() => ((*h).comment, n, (*h).comm_max),
                    _ => return,
                };
                if index < max {
                    let size = data.len().min((max - index) as usize);
                    ptr::copy_nonoverlapping(data.as_ptr(), buf.add(index as usize), size);
                }
            }
            Header::Done(v) => {
                (*h).hcrc = v;
                (*h).done = 1;
            }
        }
    }
}

// SAFETY: Unique zlib.h export. The caller lends an initialized stream,
// readable input and writable output of the advertised lengths. Input must
// remain readable until consumed. Private state is separate from both.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn inflate(s: *mut Stream, flush: c_int) -> c_int {
    // SAFETY: The caller lends the stream and private state exclusively.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    // SAFETY: inflate requires initialized next/avail fields, including a
    // writable next_out even for zero capacity. No other fields are read.
    let (src, n, dst, m) = unsafe {
        (
            (*s).next_in,
            (*s).avail_in as usize,
            (*s).next_out,
            (*s).avail_out as usize,
        )
    };
    if dst.is_null()
        || (src.is_null() && n != 0)
        || n > isize::MAX as usize
        || m > isize::MAX as usize
    {
        return STREAM_ERROR;
    }
    match state.decoder.mode {
        Mode::Mem => return MEM_ERROR,
        Mode::Sync => return STREAM_ERROR,
        _ => {}
    }
    let d = &mut state.decoder;
    // SAFETY: The history prefix contains exactly whave initialized bytes.
    // The immutable window is separate from caller input and output.
    let window = if d.whave == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(state.window, d.whave as usize) }
    };
    // SAFETY: Input is readable until consumed. Header writes may use the
    // output buffer, so wait until they finish before borrowing output.
    let mut p = unsafe {
        let data = if n == 0 {
            &[][..]
        } else {
            core::slice::from_raw_parts(src, n)
        };
        d.header(data, |event| put_header(state.header, event))
    };
    // In-place inflation can put compressed bytes at the far end of the
    // output allocation. Extend the writable prefix as input is consumed.
    loop {
        let start = p.read;
        let next = src.wrapping_add(start);
        let capacity = if start == n || src.wrapping_add(n).addr() <= dst.addr() {
            m
        } else {
            m.min(next.addr().saturating_sub(dst.addr()))
        };
        // SAFETY: These disjoint slices exclude consumed input and stop
        // before any unread bytes. Output may still be uninitialized.
        let (input, output) = unsafe {
            (
                if start == n {
                    &[][..]
                } else {
                    core::slice::from_raw_parts(next, n - start)
                },
                core::slice::from_raw_parts_mut(dst.cast(), capacity),
            )
        };
        p.read = 0;
        p = d.decode::<false>(input, output, window, flush, p);
        p.read += start;
        if capacity == m
            || p.read == start
            || p.written != capacity
            || !matches!(d.mode, Mode::Match | Mode::Copy | Mode::Lit)
        {
            break;
        }
    }
    // SAFETY: Every increment of written follows a literal, stored copy
    // or match copied from initialized history or earlier output. The
    // exclusive output borrow has ended and no other bytes are read.
    let produced = unsafe { core::slice::from_raw_parts(dst, p.written) };
    let checked_output = d.mode == Mode::Check && d.bits >= 32;
    if checked_output {
        d.checksum(produced, &mut p);
    }
    if checked_output || d.mode == Mode::Length {
        let start = p.read;
        // SAFETY: Only the unread input suffix is needed for the gzip length.
        // It does not intersect the output prefix produced above.
        let rest = if start == n {
            &[][..]
        } else {
            unsafe { core::slice::from_raw_parts(src.add(start), n - start) }
        };
        p.read = 0;
        d.trailer(rest, &mut p);
        p.read += start;
    }
    // SAFETY: Offsets are bounded by avail_in and avail_out. Update the
    // public cursor fields before any window allocator callback, as in C.
    unsafe {
        (*s).next_in = src.wrapping_add(p.read);
        (*s).avail_in = (n - p.read) as c_uint;
        (*s).next_out = dst.add(p.written);
        (*s).avail_out = (m - p.written) as c_uint;
        if let Some(msg) = p.message {
            (*s).msg = msg.as_ptr();
        }
        if let Some(check) = p.adler {
            (*s).adler = check as c_ulong;
        }
        if checked_output {
            (*s).total_out = (*s).total_out.wrapping_add(p.written as c_ulong);
        }
    }
    if d.mode == Mode::Dict {
        return 2;
    }
    let pending = if checked_output { &[][..] } else { produced };
    if d.wsize != 0
        || (!pending.is_empty() && d.mode < Mode::Bad && (d.mode < Mode::Check || flush != 4))
    {
        // SAFETY: The checked state is exclusive. Output is separate from
        // the private window and pending contains only initialized bytes.
        if unsafe { update_window(state, pending) } != OK {
            return MEM_ERROR;
        }
    }
    let d = &mut state.decoder;
    d.checksum(pending, &mut p);
    // SAFETY: Init/reset initialized totals and the decoder exclusively
    // owns the live stream. C unsigned counters wrap at their native width.
    unsafe {
        (*s).total_in = (*s).total_in.wrapping_add(p.read as c_ulong);
        (*s).total_out = (*s).total_out.wrapping_add(pending.len() as c_ulong);
        if let Some(check) = p.adler {
            (*s).adler = check as c_ulong;
        }
        (*s).data_type = d.bits as c_int
            + 64 * d.last as c_int
            + 128 * c_int::from(d.mode == Mode::Type)
            + 256 * c_int::from(matches!(d.mode, Mode::LenStart | Mode::CopyStart));
    }
    match d.mode {
        Mode::Done => 1,
        Mode::Bad => DATA_ERROR,
        _ if flush == 4 || (p.read == 0 && pending.is_empty()) => -5,
        _ => OK,
    }
}

// SAFETY: Unique zlib.h export. The caller lends an initialized stream and
// a readable input buffer for the advertised number of bytes.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateSync(s: *mut Stream) -> c_int {
    // SAFETY: The caller lends the stream and decoder exclusively.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    // SAFETY: The stream's input fields are initialized by the caller.
    let (mut src, mut remaining) = unsafe { ((*s).next_in, (*s).avail_in as usize) };
    if remaining == 0 && state.decoder.bits < 8 {
        return -5;
    }
    if remaining != 0 && src.is_null() {
        return STREAM_ERROR;
    }
    loop {
        let n = remaining.min(isize::MAX as usize);
        // SAFETY: The input contract supplies n readable bytes at this
        // offset. Use an empty slice for a potentially null next_in.
        let data = if n == 0 {
            &[][..]
        } else {
            unsafe { core::slice::from_raw_parts(src, n) }
        };
        let used = state.decoder.sync(data);
        remaining -= used;
        src = src.wrapping_add(used);
        if state.decoder.have == 4 || remaining == 0 {
            break;
        }
    }
    // SAFETY: The stream fields are writable. Reset clears stale history
    // and message but synchronized streams retain both byte totals.
    unsafe {
        (*s).next_in = src;
        (*s).total_in = (*s)
            .total_in
            .wrapping_add(((*s).avail_in - remaining as c_uint) as c_ulong);
        (*s).avail_in = remaining as c_uint;
        if state.decoder.have != 4 {
            return DATA_ERROR;
        }
        let flags = state.decoder.flags;
        state.decoder.wrap = if flags == -1 {
            0
        } else {
            state.decoder.wrap & !4
        };
        let totals = ((*s).total_in, (*s).total_out);
        reset(state, false);
        ((*s).total_in, (*s).total_out) = totals;
        state.decoder.flags = flags;
        state.decoder.mode = Mode::Type;
    }
    OK
}

mod back;
mod one_shot;
