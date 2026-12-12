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
unsafe extern "C" fn inflateInit2_(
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
unsafe extern "C" fn inflateReset(s: *mut Stream) -> c_int {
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
unsafe extern "C" fn inflateEnd(s: *mut Stream) -> c_int {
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
