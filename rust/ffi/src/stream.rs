//! Public C layouts and zlib allocator dispatch. Stream fields may be
//! uninitialized until first written, so access them individually by pointer.
use core::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use core::ptr;

pub use zlib_core::stream::*;

// SAFETY: Callback invocation requires a valid opaque context and allocation
// size. The caller must provide a zlib-compatible allocator and matching free.
type Alloc = unsafe extern "C" fn(*mut c_void, c_uint, c_uint) -> *mut c_void;
// SAFETY: The address must still be owned by the corresponding allocator.
type Free = unsafe extern "C" fn(*mut c_void, *mut c_void);

#[repr(C)]
#[derive(Default)]
pub struct Stream {
    pub next_in: *const u8,
    pub avail_in: c_uint,
    pub total_in: c_ulong,
    pub next_out: *mut u8,
    pub avail_out: c_uint,
    pub total_out: c_ulong,
    pub msg: *const c_char,
    pub state: *mut c_void,
    pub zalloc: Option<Alloc>,
    pub zfree: Option<Free>,
    pub opaque: *mut c_void,
    pub data_type: c_int,
    pub adler: c_ulong,
    pub reserved: c_ulong,
}

#[repr(C)]
pub struct GzHeader {
    pub text: c_int,
    pub time: c_ulong,
    pub xflags: c_int,
    pub os: c_int,
    pub extra: *mut u8,
    pub extra_len: c_uint,
    pub extra_max: c_uint,
    pub name: *mut u8,
    pub name_max: c_uint,
    pub comment: *mut u8,
    pub comm_max: c_uint,
    pub hcrc: c_int,
    pub done: c_int,
}

// SAFETY: Signatures match the C runtime's stdlib.h on supported platforms.
unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn free(address: *mut c_void);
}

extern "C" fn default_alloc(_: *mut c_void, count: c_uint, size: c_uint) -> *mut c_void {
    // SAFETY: malloc accepts any size. Match the unsigned C multiplication.
    unsafe { malloc(count.wrapping_mul(size) as usize) }
}

// SAFETY: Only installed as the default zfree for malloc-compatible storage.
unsafe extern "C" fn default_free(_: *mut c_void, address: *mut c_void) {
    // SAFETY: zfree's contract requires a live matching allocation or null.
    unsafe { free(address) }
}

// SAFETY: Non-null version must point to at least its first readable byte.
pub unsafe fn compatible(version: *const c_char, size: c_int) -> bool {
    // SAFETY: Short-circuit before reading the caller-provided version byte.
    !version.is_null()
        && unsafe { *version } == b'1' as c_char
        && size == size_of::<Stream>() as c_int
}

// SAFETY: Requires a writable stream with initialized allocator fields.
// Other fields may be uninitialized, including the current state pointer.
pub unsafe fn initialize(s: *mut Stream) {
    // SAFETY: Only allocator fields are read. No references span callbacks.
    unsafe {
        (*s).msg = ptr::null();
        if (*s).zalloc.is_none() {
            (*s).zalloc = Some(default_alloc);
            (*s).opaque = ptr::null_mut();
        }
        if (*s).zfree.is_none() {
            (*s).zfree = Some(default_free);
        }
    }
}

// SAFETY: Requires an initialized stream and matching allocator callbacks.
// The product must fit c_uint and the returned bytes are uninitialized.
pub unsafe fn allocate(s: *mut Stream, items: c_uint, size: c_uint) -> *mut c_void {
    // SAFETY: Initialization or state validation guarantees a live callback
    // and opaque argument. The callback receives the original two factors.
    unsafe { ((*s).zalloc.unwrap())((*s).opaque, items, size) }
}

// SAFETY: The caller transfers one live allocation from this stream.
pub unsafe fn release(s: *mut Stream, address: *mut c_void) {
    // SAFETY: State validation guarantees zfree, with its original context.
    unsafe { ((*s).zfree.unwrap())((*s).opaque, address) }
}

// SAFETY: A new stream must have its allocator fields initialized.
// These adapters bind the safe session interface to private storage.
pub unsafe fn start_codec(s: *mut Stream, codec: Codec) -> i32 {
    // SAFETY: Stream stays at its final address until end_codec.
    unsafe {
        match codec {
            Codec::Encode {
                level,
                bits,
                strategy,
            } => crate::deflate::start(s, level, 8, bits, 8, strategy),
            Codec::Decode { bits } => crate::inflate::start(s, bits),
        }
    }
}

// SAFETY: The stream owns a live codec of the specified direction.
// Both ranges must cover the advertised counts through the call.
pub unsafe fn step_codec(
    stream: &mut Stream,
    mode: Direction,
    input: *const u8,
    output: *mut u8,
    available: &mut Available,
    flush: i32,
) -> i32 {
    stream.next_in = input;
    stream.next_out = output;
    stream.avail_in = available.input;
    stream.avail_out = available.output;
    // SAFETY: Stream is exclusive and its owner pointer is refreshed on entry.
    let rc = unsafe {
        match mode {
            Direction::Read => crate::inflate::step(stream, flush),
            Direction::Write => crate::deflate::step(stream, flush),
        }
    };
    available.input = stream.avail_in;
    available.output = stream.avail_out;
    rc
}

// SAFETY: Consume the live codec once with its original allocator.
pub unsafe fn end_codec(s: *mut Stream, mode: Direction) {
    // SAFETY: The direction identifies the attached record type.
    unsafe {
        match mode {
            Direction::Read => crate::inflate::end(s),
            Direction::Write => crate::deflate::end(s),
        };
    }
}

// SAFETY: The supplied ranges are valid for their advertised lengths.
// Construct and drive the adapter here so it cannot escape the buffer loan.
pub(crate) unsafe fn run(
    codec: Codec,
    src: *const u8,
    len: usize,
    dst: *mut u8,
    capacity: usize,
) -> Result<zlib_core::one_shot::Outcome, i32> {
    struct Local {
        stream: Stream,
        src: *const u8,
        dst: *mut u8,
    }
    impl Session<usize> for Local {
        fn start(&mut self, codec: Codec) -> i32 {
            // SAFETY: The local stream is initialized and stationary.
            unsafe { start_codec(&raw mut self.stream, codec) }
        }
        fn step(
            &mut self,
            mode: Direction,
            input: usize,
            output: usize,
            available: &mut Available,
            flush: i32,
        ) -> i32 {
            // SAFETY: The one-shot driver bounds each chunk by the caller ranges.
            unsafe {
                step_codec(
                    &mut self.stream,
                    mode,
                    self.src.wrapping_add(input),
                    self.dst.wrapping_add(output),
                    available,
                    flush,
                )
            }
        }
        fn end(&mut self, mode: Direction) {
            // SAFETY: Core ends each successfully started session once.
            unsafe { end_codec(&raw mut self.stream, mode) }
        }
    }
    codec.run(
        &mut Local {
            stream: Stream::default(),
            src,
            dst,
        },
        len,
        capacity,
    )
}

// SAFETY: Requires exclusive access to initialized allocator fields and
// a setup function that attaches the zeroable record before use.
pub unsafe fn create_state<T>(s: *mut Stream, setup: impl FnOnce(*mut T) -> i32) -> i32 {
    // SAFETY: The C allocator supplies aligned, exclusive storage. Callers
    // use only records whose all-zero bit pattern is valid.
    unsafe {
        create(
            size_of::<T>() as u32,
            |n, size| ptr::NonNull::new(allocate(s, n, size).cast::<T>()),
            |record| {
                let p = record.as_ptr();
                p.write_bytes(0, 1);
                (*s).state = p.cast();
                setup(p)
            },
            |record| {
                release(s, record.as_ptr().cast());
                (*s).state = ptr::null_mut();
            },
        )
    }
}

// SAFETY: Publish reset results to the live owner. The stream's other
// fields, including next_in and next_out, may be uninitialized.
pub unsafe fn publish_reset(s: *mut Stream, reset: Reset) {
    // SAFETY: The owner lends each result field for writing.
    unsafe {
        (*s).total_in = 0;
        (*s).total_out = 0;
        (*s).msg = ptr::null();
        (*s).data_type = reset.kind;
        if let Some(check) = reset.check {
            (*s).adler = check.into();
        }
    }
}

pub struct Bytes {
    data: *const u8,
    len: u32,
}

impl Bytes {
    // SAFETY: Only pass a readable range live through the entire dictionary
    // operation. Null is allowed only for an empty dictionary.
    pub unsafe fn new(data: *const u8, len: u32) -> Self {
        Self { data, len }
    }
}

impl Dictionary for Bytes {
    fn len(&self) -> u32 {
        self.len
    }
    fn range(&self, offset: usize, n: usize) -> &[u8] {
        if n == 0 {
            return &[];
        }
        assert!(
            n <= isize::MAX as usize
                && offset <= self.len as usize
                && n <= self.len as usize - offset
        );
        // SAFETY: The bounds check covers the requested portion of the
        // readable range. The borrow ends before the caller regains ownership.
        unsafe { core::slice::from_raw_parts(self.data.wrapping_add(offset), n) }
    }
}
