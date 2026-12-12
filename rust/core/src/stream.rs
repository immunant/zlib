//! Shared stream outcomes and callback-owned storage.
pub const OK: i32 = 0;
pub const STREAM_ERROR: i32 = -2;
pub const DATA_ERROR: i32 = -3;
pub const MEM_ERROR: i32 = -4;
pub const VERSION_ERROR: i32 = -6;

pub const END: i32 = 1;
pub const NEED_DICT: i32 = 2;
pub const BUFFER_ERROR: i32 = -5;

pub fn message(code: i32) -> &'static core::ffi::CStr {
    match code {
        2 => c"need dictionary",
        1 => c"stream end",
        -1 => c"file error",
        -2 => c"stream error",
        -3 => c"data error",
        -4 => c"insufficient memory",
        -5 => c"buffer error",
        -6 => c"incompatible version",
        _ => c"",
    }
}

/// Request every region even on failure. The caller can publish partial
/// ownership before reporting an error and releasing in reverse order.
pub fn acquire<T, const N: usize>(
    sizes: [(u32, u32); N],
    mut request: impl FnMut(u32, u32) -> Option<T>,
) -> [Option<T>; N] {
    sizes.map(|(count, size)| request(count, size))
}

pub fn release_all<T, const N: usize>(regions: [Option<T>; N], free: impl FnMut(T)) {
    regions.into_iter().rev().flatten().for_each(free);
}

#[cfg(test)]
mod tests;
