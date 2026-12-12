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

/// Allocation of the stream record precedes decoder option validation.
/// Initialization owns the record on success, rollback owns it on error.
pub fn create<T: Copy>(
    size: u32,
    allocate: impl FnOnce(u32, u32) -> Option<T>,
    initialize: impl FnOnce(T) -> i32,
    rollback: impl FnOnce(T),
) -> i32 {
    let Some(state) = allocate(1, size) else {
        return MEM_ERROR;
    };
    let status = initialize(state);
    if status != OK {
        rollback(state);
    }
    status
}

#[derive(Clone, Copy)]
pub enum Codec {
    Encode {
        level: i32,
        bits: i32,
        strategy: i32,
    },
    Decode {
        bits: i32,
    },
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Available {
    pub input: u32,
    pub output: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Direction {
    Read,
    Write,
}

impl Codec {
    pub fn direction(self) -> Direction {
        match self {
            Self::Encode { .. } => Direction::Write,
            Self::Decode { .. } => Direction::Read,
        }
    }
}

/// One-shot operations use offsets, files also select the backing region.
/// Both drive the same codec and report the remaining capacity after a step.
pub trait Session<P> {
    fn start(&mut self, codec: Codec) -> i32;
    fn step(
        &mut self,
        mode: Direction,
        input: P,
        output: P,
        available: &mut Available,
        flush: i32,
    ) -> i32;
    fn end(&mut self, mode: Direction);
}

pub struct Reset {
    pub check: Option<u32>,
    pub kind: i32,
}

/// A dictionary can exceed the largest addressable Rust slice on 32-bit
/// systems. Read only bounded segments and keep the final window.
pub trait Dictionary {
    fn len(&self) -> u32;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn range(&self, offset: usize, n: usize) -> &[u8];
    fn suffix(&self, width: u32) -> &[u8] {
        let n = self.len().min(width);
        self.range((self.len() - n) as usize, n as usize)
    }
    fn id(&self, mut seed: u32) -> u32 {
        let mut start = 0;
        while start < self.len() as usize {
            let n = (self.len() as usize - start).min(isize::MAX as usize);
            seed = crate::adler::update(seed, self.range(start, n));
            start += n;
        }
        seed
    }
}

#[cfg(test)]
mod tests;
