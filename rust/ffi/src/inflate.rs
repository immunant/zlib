//! C entry points adapted from inflate.c. A non-null stream must be a
//! writable z_stream, with exclusive access to its opaque state during a
//! call. Only the allocator fields must be initialized before init.
use crate::stream::*;
use core::ffi::{c_char, c_int, c_long, c_uint, c_ulong};
use core::ptr;
use zlib_core::inflate::{Inflate, Mode};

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
    // SAFETY: The owner is separate from its decoder.
    unsafe {
        publish_reset(state.owner, state.decoder.reset_result());
    }
}

// SAFETY: Requires a checked or freshly allocated state. A live window
// belongs to this stream's allocator and may be released on size change.
unsafe fn configure(state: &mut State, bits: c_int) -> c_int {
    // SAFETY: Only discard a live unborrowed window belonging to this
    // owner. Publish reset results only on successful configuration.
    unsafe {
        let result = state.decoder.configure(bits, || {
            if !state.window.is_null() {
                release(state.owner, state.window.cast());
                state.window = ptr::null_mut();
            }
        });
        match result {
            Err(code) => code,
            Ok(reset) => {
                state.header = ptr::null_mut();
                publish_reset(state.owner, reset);
                OK
            }
        }
    }
}

// SAFETY: Unique inflateInit_ export. Requires the zlib.h initialization
// contract and a readable version byte when version is non-null.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateInit_(s: *mut Stream, version: *const c_char, size: c_int) -> c_int {
    // SAFETY: A non-null version is readable. Forward the default width
    // to the private initialization path after ABI validation.
    unsafe {
        if !compatible(version, size) {
            return VERSION_ERROR;
        }
        start(s, 15)
    }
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

    // SAFETY: Forward the validated ABI arguments and their original ranges.
    unsafe { start(s, bits) }
}

// SAFETY: Requires the same stream and storage contract as inflateInit2_.
pub(crate) unsafe fn start(s: *mut Stream, bits: c_int) -> c_int {
    if s.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: s is writable with initialized allocator fields. The callback
    // supplies an exclusive allocation for State or null. All-zero is valid
    // for its integers, raw pointers and Mode::Head. Attach before resetting
    // and undo attachment after freeing if the configuration is invalid.
    unsafe {
        initialize(s);
        create_state(s, |p: *mut State| {
            (*p).owner = s;
            configure(&mut *p, bits)
        })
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
    // SAFETY: Forward the validated ABI arguments and their original ranges.
    unsafe { restart(s) }
}

// SAFETY: Requires the same stream and storage contract as inflateReset.
pub(crate) unsafe fn restart(s: *mut Stream) -> c_int {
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
    // SAFETY: Forward the validated ABI arguments and their original ranges.
    unsafe { end(s) }
}

// SAFETY: Requires the same stream and storage contract as inflateEnd.
pub(crate) unsafe fn end(s: *mut Stream) -> c_int {
    // SAFETY: Validate before taking ownership. Release the optional window
    // first, then state itself, leaving no live state pointer on the stream.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        release_all(
            [(*s).state, state.window.cast()].map(ptr::NonNull::new),
            |p| release(s, p.as_ptr()),
        );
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
    state.decoder.validate(check != 0);
    OK
}

// SAFETY: Unique inflateUndermine export for the default strict distance policy.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateUndermine(s: *mut Stream, _: c_int) -> c_int {
    // SAFETY: The stream contract grants exclusive access during this call.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    state.decoder.undermine()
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
    c_int::from(state.decoder.sync_point())
}

// SAFETY: Unique inflateGetHeader export. For gzip mode the caller must lend
// a writable gz_header through header processing or the next reset/end.
#[unsafe(no_mangle)]
unsafe extern "C" fn inflateGetHeader(s: *mut Stream, header: *mut GzHeader) -> c_int {
    // SAFETY: The caller lends the stream for this call.
    let Some(state) = (unsafe { checked(s) }) else {
        return STREAM_ERROR;
    };
    if !state.decoder.accepts_header() || header.is_null() {
        return STREAM_ERROR;
    }
    state.header = header;
    // SAFETY: Header is writable by contract. The other fields may be uninitialized.
    unsafe {
        (*header).done = 0;
    }
    OK
}

// The optional allocation is owned by the stream allocator.
struct History<'a> {
    owner: *mut Stream,
    slot: &'a mut *mut u8,
}
impl Window for History<'_> {
    type Byte = MaybeUninit<u8>;
    fn history(&self, have: usize) -> &[u8] {
        if have == 0 {
            return &[];
        }
        // SAFETY: whave records the initialized prefix of this window.
        unsafe { core::slice::from_raw_parts(*self.slot, have) }
    }
    fn reserve(&mut self, size: u32) -> Option<&mut [MaybeUninit<u8>]> {
        if self.slot.is_null() {
            // SAFETY: The checked stream's allocator supplies exclusive storage.
            *self.slot = unsafe { allocate(self.owner, size, 1) }.cast();
            if self.slot.is_null() {
                return None;
            }
        }
        // SAFETY: Window configuration releases the allocation on size change.
        Some(unsafe { core::slice::from_raw_parts_mut(self.slot.cast(), size as usize) })
    }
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
    if len != 0 && dictionary.is_null() {
        return STREAM_ERROR;
    }
    // SAFETY: Lend only the advertised bytes, separate from the history.
    let bytes = unsafe { Bytes::new(dictionary, len) };
    state.decoder.set_dictionary(
        &mut History {
            owner: s,
            slot: &mut state.window,
        },
        &bytes,
    )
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
        // SAFETY: The window prefix is initialized and the destination
        // holds whave bytes split into two disjoint ranges.
        unsafe {
            let window = core::slice::from_raw_parts(state.window, have);
            state.decoder.dictionary(window, |offset, bytes| {
                ptr::copy_nonoverlapping(bytes.as_ptr(), dictionary.add(offset), bytes.len());
            });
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
        state.decoder.copy(
            size_of::<State>() as u32,
            !state.window.is_null(),
            |n, size| ptr::NonNull::new(allocate(source, n, size)),
            |p| release(source, p.as_ptr()),
            |record, storage| {
                let copy = record.as_ptr().cast::<State>();
                let window = storage
                    .map_or(ptr::null_mut(), ptr::NonNull::as_ptr)
                    .cast::<u8>();
                ptr::copy_nonoverlapping(source, dest, 1);
                ptr::copy_nonoverlapping(state, copy, 1);
                (*copy).owner = dest;
                if !window.is_null() {
                    ptr::copy_nonoverlapping(state.window, window, state.decoder.whave as usize);
                }
                (*copy).window = window;
                (*dest).state = copy.cast();
            },
        )
    }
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
            Header::Os(flags, os) => {
                (*h).xflags = flags.into();
                (*h).os = os.into();
            }
            Header::ExtraLength(v) => (*h).extra_len = v,
            Header::Absent(mode) => match mode {
                Mode::Extra => (*h).extra = ptr::null_mut(),
                Mode::Name => (*h).name = ptr::null_mut(),
                _ => (*h).comment = ptr::null_mut(),
            },
            Header::Field(mode, n, data) => {
                let (buf, total, max) = match mode {
                    Mode::Extra if !(*h).extra.is_null() => {
                        ((*h).extra, (*h).extra_len, (*h).extra_max)
                    }
                    Mode::Name if !(*h).name.is_null() => ((*h).name, 0, (*h).name_max),
                    Mode::Comment if !(*h).comment.is_null() => ((*h).comment, 0, (*h).comm_max),
                    _ => return,
                };
                if let Some((index, size)) =
                    zlib_core::inflate::decode::field_range(mode, n, total, max, data.len())
                {
                    ptr::copy_nonoverlapping(data.as_ptr(), buf.add(index), size);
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
unsafe extern "C" fn inflate(s: *mut Stream, flush: c_int) -> c_int {
    // SAFETY: Forward the validated ABI arguments and their original ranges.
    unsafe { step(s, flush) }
}

// SAFETY: Requires the same stream and storage contract as inflate.
pub(crate) unsafe fn step(s: *mut Stream, flush: c_int) -> c_int {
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
    let mut io = Ranges { src, n, dst, m };
    let mut history = History {
        owner: s,
        slot: &mut state.window,
    };
    // SAFETY: Header events update only registered fields. Cursor updates
    // reflect the initialized prefix and precede any allocation callback.
    unsafe {
        state.decoder.process(
            &mut io,
            &mut history,
            flush,
            m,
            |event| put_header(state.header, event),
            |update| match update {
                Update::Cursors(p, checked_output) => {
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
                Update::Totals(p, pending, kind) => {
                    (*s).total_in = (*s).total_in.wrapping_add(p.read as c_ulong);
                    (*s).total_out = (*s).total_out.wrapping_add(pending as c_ulong);
                    if let Some(check) = p.adler {
                        (*s).adler = check.into();
                    }
                    (*s).data_type = kind;
                }
            },
        )
    }
}

use core::mem::MaybeUninit;
use zlib_core::inflate::driver::{Buffers, Update, Window};

// These ranges are lent exclusively to process for a single call.
struct Ranges {
    src: *const u8,
    n: usize,
    dst: *mut u8,
    m: usize,
}

impl Buffers for Ranges {
    type Byte = MaybeUninit<u8>;
    fn input(&self, offset: usize) -> &[u8] {
        if offset == self.n {
            return &[];
        }
        // SAFETY: Only unread bytes are borrowed, disjoint from produced data.
        unsafe { core::slice::from_raw_parts(self.src.add(offset), self.n - offset) }
    }
    fn split(&mut self, start: usize) -> (&[u8], &mut [MaybeUninit<u8>]) {
        let Self { src, n, dst, m } = *self;
        let next = src.wrapping_add(start);
        let capacity = if start == n || src.wrapping_add(n).addr() <= dst.addr() {
            m
        } else {
            m.min(next.addr().saturating_sub(dst.addr()))
        };
        // SAFETY: These disjoint slices exclude consumed input and stop
        // before any unread bytes. Output may still be uninitialized.
        unsafe {
            (
                if start == n {
                    &[][..]
                } else {
                    core::slice::from_raw_parts(next, n - start)
                },
                core::slice::from_raw_parts_mut(dst.cast(), capacity),
            )
        }
    }
    fn produced(&self, count: usize) -> &[u8] {
        // SAFETY: The decoder writes each byte before advancing written.
        unsafe { core::slice::from_raw_parts(self.dst, count) }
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
    let (src, len) = unsafe { ((*s).next_in, (*s).avail_in as usize) };
    if len != 0 && src.is_null() {
        return STREAM_ERROR;
    }
    let (used, rc) = state.decoder.synchronize(len, |offset, n, d| {
        // SAFETY: Each bounded chunk belongs to the unread input suffix.
        let bytes = if n == 0 {
            &[][..]
        } else {
            unsafe { core::slice::from_raw_parts(src.add(offset), n) }
        };
        d.sync(bytes)
    });
    // SAFETY: Publish only consumed bytes and reset fields, preserving totals.
    unsafe {
        (*s).next_in = src.wrapping_add(used);
        (*s).avail_in -= used as u32;
        (*s).total_in = (*s).total_in.wrapping_add(used as c_ulong);
        if rc == OK {
            state.header = ptr::null_mut();
            (*s).msg = ptr::null();
            let reset = state.decoder.reset_result();
            (*s).data_type = reset.kind;
            if let Some(check) = reset.check {
                (*s).adler = check.into();
            }
        }
    }
    rc
}

mod back;
mod one_shot;
