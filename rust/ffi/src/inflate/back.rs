//! Raw callback decoding adapted from infback.c.
use super::*;
use core::ffi::c_void;
use zlib_core::inflate::decode::Progress;

// SAFETY: Input callbacks supply a readable buffer until the next request
// or return, disjoint from the caller-owned output window.
type Input = unsafe extern "C" fn(*mut c_void, *mut *const u8) -> c_uint;
// SAFETY: Output callbacks may inspect the supplied bytes but must preserve
// the window contents until inflateBack returns.
type Output = unsafe extern "C" fn(*mut c_void, *mut u8, c_uint) -> c_int;

// SAFETY: Unique zlib.h entry. The caller supplies initialized allocator
// fields, a readable version byte and a window of 1 << bits writable bytes
// valid for the lifetime of this callback stream.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateBackInit_(
    s: *mut Stream,
    bits: c_int,
    window: *mut u8,
    version: *const c_char,
    size: c_int,
) -> c_int {
    // SAFETY: The version string is null or readable by the init contract.
    if !unsafe { compatible(version, size) } {
        return VERSION_ERROR;
    }
    if s.is_null() || window.is_null() || !(8..=15).contains(&bits) {
        return STREAM_ERROR;
    }
    // SAFETY: Initialization touches only allocator fields and msg. A
    // successful allocation is exclusive and aligned. All-zero represents
    // valid integers, Mode::Head and null raw pointers in State.
    unsafe {
        initialize(s);
        let p = allocate(s, 1, size_of::<State>() as c_uint).cast::<State>();
        if p.is_null() {
            return MEM_ERROR;
        }
        p.write_bytes(0, 1);
        (*p).owner = s;
        (*p).window = window;
        (*p).decoder.wbits = bits as u32;
        (*p).decoder.wsize = 1 << bits;
        (*p).decoder.dmax = 32768;
        (*p).decoder.sane = 1;
        (*s).state = p.cast();
    }
    OK
}

// SAFETY: Unique zlib.h entry. The caller lends the callback stream
// exclusively, including live descriptors and the window registered at
// initialization. Callbacks obey the contracts above and do not reenter.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateBack(
    s: *mut Stream,
    input: Option<Input>,
    in_desc: *mut c_void,
    output: Option<Output>,
    out_desc: *mut c_void,
) -> c_int {
    // SAFETY: State and allocator fields are initialized by inflateBackInit_.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    let window = state.window;
    let d = &mut state.decoder;
    let size = d.wsize as usize;
    if window.is_null() || size == 0 {
        return STREAM_ERROR;
    }
    d.reset(true);
    d.mode = Mode::TypeDo;
    d.whave = 0;
    // SAFETY: The stream is writable. A null next_in permits uninitialized
    // avail_in and causes the first input to be requested from the callback.
    let (mut next, mut have) = unsafe {
        (*s).msg = ptr::null();
        let next = (*s).next_in;
        (next, if next.is_null() { 0 } else { (*s).avail_in })
    };
    let mut written = 0;
    let mut need_input = have == 0;
    let mut rc = loop {
        if need_input {
            let Some(pull) = input else {
                break STREAM_ERROR;
            };
            // SAFETY: The live callback has writable storage for next and
            // supplies a separate readable input buffer on success.
            have = unsafe { pull(in_desc, &mut next) };
            if have == 0 || next.is_null() {
                next = ptr::null();
                have = 0;
                break -5;
            }
        }
        let n = (have as usize).min(isize::MAX as usize);
        // SAFETY: Nonempty input is valid until the next pull. The separate
        // window remains exclusively lent during decode and may initially
        // contain uninitialized bytes. No slice borrow spans a callback.
        let (src, dst) = unsafe {
            (
                if n == 0 {
                    &[][..]
                } else {
                    core::slice::from_raw_parts(next, n)
                },
                core::slice::from_raw_parts_mut(window.cast(), size),
            )
        };
        let result = d.decode::<true>(
            src,
            dst,
            &[],
            0,
            Progress {
                written,
                ..Progress::default()
            },
        );
        // SAFETY: The C implementation publishes the fast path's cursors
        // before resuming the ordinary loop. All offsets are in bounds.
        unsafe {
            if let Some((read, put)) = result.fast_exit {
                (*s).next_in = next.add(read);
                (*s).avail_in = have - read as c_uint;
                (*s).next_out = window.add(put);
                (*s).avail_out = (size - put) as c_uint;
            }
            if let Some(msg) = result.message {
                (*s).msg = msg.as_ptr();
            }
        }
        next = next.wrapping_add(result.read);
        have -= result.read as c_uint;
        written = result.written;
        if d.mode == Mode::Done {
            break 1;
        }
        if d.mode == Mode::Bad {
            break DATA_ERROR;
        }
        // Stored blocks pull before requesting room. Literals and matches
        // have already consumed their codes and need room first.
        if written == size
            && (matches!(d.mode, Mode::Lit | Mode::Match) || (d.mode == Mode::Copy && have != 0))
        {
            written = 0;
            d.whave = d.wsize;
            let Some(push) = output else {
                break STREAM_ERROR;
            };
            // SAFETY: The entire window has been initialized. The descriptor
            // stays live and the callback must leave the history unchanged.
            if unsafe { push(out_desc, window, d.wsize) } != 0 {
                break -5;
            }
            need_input = false;
        } else {
            need_input = have == 0;
        }
    };
    if written != 0 {
        let Some(push) = output else {
            return STREAM_ERROR;
        };
        // SAFETY: Only the initialized output prefix is given to the final
        // callback, including partial output on input or format errors.
        if unsafe { push(out_desc, window, written as c_uint) } != 0 && rc == 1 {
            rc = -5;
        }
    }
    // SAFETY: The stream remains writable and next/have describe the
    // remaining input or null and zero after an input callback failure.
    unsafe {
        (*s).next_in = next;
        (*s).avail_in = have;
    }
    rc
}

// SAFETY: Unique zlib.h entry. The initialized stream owns one opaque
// allocation. Its output window always remains the caller's property.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateBackEnd(s: *mut Stream) -> c_int {
    // SAFETY: Check the live state and release callback before transferring
    // the state allocation exactly once. No other fields are required.
    unsafe {
        if s.is_null() || (*s).state.is_null() || (*s).zfree.is_none() {
            return STREAM_ERROR;
        }
        release(s, (*s).state);
        (*s).state = ptr::null_mut();
    }
    OK
}
