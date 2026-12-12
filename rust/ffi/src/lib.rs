//! C ABI for the Rust port of zlib. See the root LICENSE.
#![deny(unsafe_op_in_unsafe_fn)]
#![allow(non_snake_case)]
#![cfg_attr(all(not(test), panic = "abort"), no_std)]

// Keep the static C library independent of the Rust unwinder and backtrace
// runtime. The release profile already requires aborting on panic.
#[cfg(all(not(test), panic = "abort"))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    // SAFETY: The C runtime provides abort with no arguments or return.
    unsafe extern "C" {
        fn abort() -> !;
    }
    // SAFETY: abort has no preconditions.
    unsafe { abort() }
}

use core::ffi::{c_char, c_int, c_uint, c_ulong};
use zlib_core::{adler, crc};

// Default builds use off_t on Linux and macOS and long long on Windows.
#[cfg(all(target_os = "linux", target_env = "gnu", target_pointer_width = "32"))]
type Offset = core::ffi::c_long;
#[cfg(not(all(target_os = "linux", target_env = "gnu", target_pointer_width = "32")))]
type Offset = i64;

// SAFETY: Exported once with the prototype in zlib.h. The string lives forever.
#[unsafe(no_mangle)]
pub extern "C" fn zlibVersion() -> *const c_char {
    c"1.3.2.1-motley".as_ptr()
}

// SAFETY: Unique zlib.h export for the default configuration.
#[unsafe(no_mangle)]
pub extern "C" fn zlibCompileFlags() -> c_ulong {
    const fn size_code<T>() -> c_ulong {
        match size_of::<T>() {
            2 => 0,
            4 => 1,
            8 => 2,
            _ => 3,
        }
    }
    size_code::<c_uint>()
        | size_code::<c_ulong>() << 2
        | size_code::<*const ()>() << 4
        | size_code::<Offset>() << 6
}

// SAFETY: Unique zlib.h export returning only static C strings.
#[unsafe(no_mangle)]
pub extern "C" fn zError(code: c_int) -> *const c_char {
    zlib_core::stream::message(code).as_ptr()
}

// SAFETY: Only the C checksum entry points call this helper. They require a
// non-null input to be readable and immutable for all len bytes.
unsafe fn checksum(
    mut seed: u32,
    mut data: *const u8,
    mut len: usize,
    update: fn(u32, &[u8]) -> u32,
) -> c_ulong {
    loop {
        // A C size_t can be wider than Rust's maximum slice length.
        let n = len.min(isize::MAX as usize);
        // SAFETY: The caller supplies a single initialized byte array. This
        // slice is bounded by both the remaining input and isize::MAX, and
        // the safe update function cannot retain a borrow.
        let bytes = unsafe { core::slice::from_raw_parts(data, n) };
        seed = update(seed, bytes);
        len -= n;
        if len == 0 {
            return seed.into();
        }
        data = data.wrapping_add(n);
    }
}

/// # Safety
/// A non-null buffer must be readable and immutable for the indicated length
/// within a single allocation during this call.
// SAFETY: This is the unique adler32_z symbol with the signature from zlib.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn adler32_z(seed: c_ulong, data: *const u8, len: usize) -> c_ulong {
    // SAFETY: The private adapter accepts the same caller ranges.
    unsafe { adler_bytes(seed, data, len) }
}

// SAFETY: Requires the storage contract of adler32_z.
unsafe fn adler_bytes(seed: c_ulong, data: *const u8, len: usize) -> c_ulong {
    if data.is_null() {
        return 1;
    }
    // SAFETY: Null was handled above and the caller guarantees the buffer.
    unsafe { checksum(seed as u32, data, len, adler::update) }
}

/// # Safety
/// The same buffer requirements apply as for adler32_z.
// SAFETY: Unique export with the legacy unsigned int length in zlib.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn adler32(seed: c_ulong, data: *const u8, len: c_uint) -> c_ulong {
    // SAFETY: Same pointer and byte count, with a lossless length conversion.
    unsafe { adler_bytes(seed, data, len as usize) }
}

#[allow(clippy::useless_conversion)] // Offset is narrower on 32-bit glibc.
// SAFETY: Unique zlib.h export with platform z_off_t.
#[unsafe(no_mangle)]
pub extern "C" fn adler32_combine(first: c_ulong, second: c_ulong, len: Offset) -> c_ulong {
    adler::combine(first as u32, second as u32, len.into()) as c_ulong
}

// SAFETY: Unique zlib.h export with signed 64-bit z_off64_t.
#[unsafe(no_mangle)]
pub extern "C" fn adler32_combine64(first: c_ulong, second: c_ulong, len: i64) -> c_ulong {
    adler::combine(first as u32, second as u32, len) as c_ulong
}

// SAFETY: Unique zlib.h export. The table is immutable and has static lifetime.
#[unsafe(no_mangle)]
pub extern "C" fn get_crc_table() -> *const u32 {
    crc::TABLE.as_ptr()
}

/// # Safety
/// A non-null buffer must be readable and immutable for len bytes within
/// one allocation for the duration of this call.
// SAFETY: Unique zlib.h export using the z_size_t byte count.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn crc32_z(seed: c_ulong, data: *const u8, len: usize) -> c_ulong {
    // SAFETY: The private adapter accepts the same caller ranges.
    unsafe { crc_bytes(seed, data, len) }
}

// SAFETY: Requires the storage contract of crc32_z.
unsafe fn crc_bytes(seed: c_ulong, data: *const u8, len: usize) -> c_ulong {
    if data.is_null() {
        return 0;
    }
    // SAFETY: Null was handled above and the caller guarantees the buffer.
    unsafe { checksum(seed as u32, data, len, crc::update) }
}

/// # Safety
/// The same buffer requirements apply as for crc32_z.
// SAFETY: Unique zlib.h export with the legacy unsigned int byte count.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn crc32(seed: c_ulong, data: *const u8, len: c_uint) -> c_ulong {
    // SAFETY: Forward the same pointer and byte count without narrowing.
    unsafe { crc_bytes(seed, data, len as usize) }
}

#[allow(clippy::useless_conversion)] // Offset is narrower on 32-bit glibc.
// SAFETY: Unique zlib.h export with platform z_off_t.
#[unsafe(no_mangle)]
pub extern "C" fn crc32_combine_gen(len: Offset) -> c_ulong {
    crc::operator(len.into()).into()
}

// SAFETY: Unique zlib.h export accepting signed 64-bit z_off64_t.
#[unsafe(no_mangle)]
pub extern "C" fn crc32_combine_gen64(len: i64) -> c_ulong {
    crc::operator(len).into()
}

// SAFETY: Unique zlib.h export with the three uLong arguments.
#[unsafe(no_mangle)]
pub extern "C" fn crc32_combine_op(first: c_ulong, second: c_ulong, op: c_ulong) -> c_ulong {
    crc::combine(first as u32, second as u32, op as u32).into()
}

#[allow(clippy::useless_conversion)] // Offset is narrower on 32-bit glibc.
// SAFETY: Unique zlib.h export with platform z_off_t.
#[unsafe(no_mangle)]
pub extern "C" fn crc32_combine(first: c_ulong, second: c_ulong, len: Offset) -> c_ulong {
    crc::combine(first as u32, second as u32, crc::operator(len.into())).into()
}

// SAFETY: Unique zlib.h export accepting signed 64-bit z_off64_t.
#[unsafe(no_mangle)]
pub extern "C" fn crc32_combine64(first: c_ulong, second: c_ulong, len: i64) -> c_ulong {
    crc::combine(first as u32, second as u32, crc::operator(len)).into()
}

mod deflate;
mod gzip;
mod inflate;
mod stream;

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests;
