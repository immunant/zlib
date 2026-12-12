//! Public C layouts and zlib allocator dispatch. Stream fields may be
//! uninitialized until first written, so access them individually by pointer.
use core::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use core::ptr;

pub const OK: c_int = 0;
pub const STREAM_ERROR: c_int = -2;
pub const DATA_ERROR: c_int = -3;
pub const MEM_ERROR: c_int = -4;
pub const VERSION_ERROR: c_int = -6;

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
