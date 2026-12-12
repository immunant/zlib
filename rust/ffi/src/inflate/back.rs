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
    // SAFETY: The stream is writable. A null next_in permits uninitialized
    // avail_in and causes the first input to be requested from the callback.
    let (next, have) = unsafe {
        (*s).msg = ptr::null();
        let next = (*s).next_in;
        (next, if next.is_null() { 0 } else { (*s).avail_in })
    };

    d.back(
        have,
        &mut Adapter {
            s,
            input,
            in_desc,
            output,
            out_desc,
            window,
            size,
            next,
        },
    )
}

struct Adapter {
    s: *mut Stream,
    input: Option<Input>,
    in_desc: *mut c_void,
    output: Option<Output>,
    out_desc: *mut c_void,
    window: *mut u8,
    size: usize,
    next: *const u8,
}

impl zlib_core::inflate::driver::Callbacks for Adapter {
    fn pull(&mut self) -> Option<u32> {
        let pull = self.input?;
        // SAFETY: The live callback supplies readable bytes until the next pull.
        let n = unsafe { pull(self.in_desc, &mut self.next) };
        if n == 0 || self.next.is_null() {
            self.next = ptr::null();
            Some(0)
        } else {
            Some(n)
        }
    }
    fn buffers(&mut self, n: usize) -> (&[u8], &mut [MaybeUninit<u8>]) {
        let (next, window, size) = (self.next, self.window, self.size);
        // SAFETY: Nonempty input is valid until the next pull. The separate
        // window remains exclusively lent during decode and may initially
        // contain uninitialized bytes. No slice borrow spans a callback.
        unsafe {
            (
                if n == 0 {
                    &[][..]
                } else {
                    core::slice::from_raw_parts(next, n)
                },
                core::slice::from_raw_parts_mut(window.cast(), size),
            )
        }
    }
    fn advance(&mut self, result: &Progress, have: u32) {
        let (s, next, window, size) = (self.s, self.next, self.window, self.size);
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

        self.next = next.wrapping_add(result.read);
    }
    fn push(&mut self, count: u32) -> Option<bool> {
        let push = self.output?;
        // SAFETY: The decoder initialized count bytes. The callback preserves history.
        Some(unsafe { push(self.out_desc, self.window, count) } == 0)
    }
    fn finish(&mut self, remaining: u32) {
        // SAFETY: The stream remains writable throughout callback processing.
        unsafe {
            (*self.s).next_in = self.next;
            (*self.s).avail_in = remaining;
        }
    }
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
