//! Inflate state transitions adapted from inflate.c and inflate.h.
//! The allocation size is observable through zalloc. Keep the same C field
//! widths and store offsets instead of pointers into the decoding tables.

use core::ffi::{c_long, c_ulong};
pub mod decode;
pub mod tables;

#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Mode {
    Head = 0,
    Flags,
    Time,
    Os,
    Exlen,
    Extra,
    Name,
    Comment,
    Hcrc,
    DictId,
    Dict,
    Type,
    TypeDo,
    Stored,
    CopyStart,
    Copy,
    Table,
    LenLens,
    CodeLens,
    LenStart,
    Len,
    LenExt,
    Dist,
    DistExt,
    Match,
    Lit,
    Check,
    Length,
    Done,
    Bad,
    Mem,
    Sync,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Code {
    pub op: u8,
    pub bits: u8,
    pub val: u16,
}

#[repr(C)]
pub struct Inflate {
    pub mode: Mode,
    pub last: u32,
    pub wrap: i32,
    pub havedict: u32,
    pub flags: i32,
    pub dmax: u32,
    pub check: c_ulong,
    pub total: c_ulong,
    pub wbits: u32,
    pub wsize: u32,
    pub whave: u32,
    pub wnext: u32,
    pub hold: c_ulong,
    pub bits: u32,
    pub length: u32,
    pub offset: u32,
    pub extra: u32,
    pub lencode: usize,
    pub distcode: usize,
    pub lenbits: u32,
    pub distbits: u32,
    pub ncode: u32,
    pub nlen: u32,
    pub ndist: u32,
    pub have: u32,
    pub next: usize,
    pub lens: [u16; 320],
    pub work: [u16; 288],
    pub codes: [Code; 852 + 592],
    pub sane: i32,
    pub back: i32,
    pub was: u32,
}

pub fn window_config(bits: i32) -> Option<(i32, u32)> {
    let (wrap, width) = match bits {
        -15..=-8 => (0, -bits),
        0..=47 => ((bits >> 4) + 5, bits & 15),
        _ => return None,
    };
    if (1..8).contains(&width) {
        None
    } else {
        Some((wrap, width as u32))
    }
}

impl Inflate {
    pub fn reset(&mut self, keep_window: bool) {
        if !keep_window {
            self.wsize = 0;
            self.whave = 0;
            self.wnext = 0;
        }
        self.total = 0;
        self.mode = Mode::Head;
        self.last = 0;
        self.havedict = 0;
        self.flags = -1;
        self.dmax = 32768;
        self.hold = 0;
        self.bits = 0;
        self.lencode = 0;
        self.distcode = 0;
        self.next = 0;
        self.sane = 1;
        self.back = -1;
    }

    pub fn prime(&mut self, bits: i32, value: i32) -> bool {
        if bits < 0 {
            self.hold = 0;
            self.bits = 0;
        } else if bits > 0 {
            if bits > 16 || self.bits + bits as u32 > 32 {
                return false;
            }
            let mask = (1 << bits) - 1;
            self.hold |= ((value & mask) as c_ulong) << self.bits;
            self.bits += bits as u32;
        }
        true
    }

    pub fn mark(&self) -> c_long {
        let low = match self.mode {
            Mode::Copy => self.length,
            Mode::Match => self.was - self.length,
            _ => 0,
        };
        ((self.back as c_long) << 16) + low as c_long
    }
}

impl Inflate {
    /// Append history without reading any uninitialized bytes in the window.
    /// Until the ring is full the valid prefix ends at wnext.
    pub fn append_history(&mut self, window: &mut [core::mem::MaybeUninit<u8>], data: &[u8]) {
        fn write(dest: &mut [core::mem::MaybeUninit<u8>], src: &[u8]) {
            for (slot, &byte) in dest.iter_mut().zip(src) {
                slot.write(byte);
            }
        }
        let size = window.len();
        self.wsize = size as u32;
        if data.len() >= size {
            write(window, &data[data.len() - size..]);
            self.wnext = 0;
            self.whave = self.wsize;
            return;
        }
        let start = self.wnext as usize;
        let first = (size - start).min(data.len());
        write(&mut window[start..start + first], &data[..first]);
        write(&mut window[..data.len() - first], &data[first..]);
        self.wnext = ((start + data.len()) & (size - 1)) as u32;
        self.whave = self.wsize.min(self.whave + data.len() as u32);
    }
}
