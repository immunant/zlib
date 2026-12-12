//! Inflate call sequencing, including partial output and history allocation.
use super::{
    Inflate, Mode, Slot,
    decode::{Header, Progress},
};
use crate::stream::*;

pub trait Buffers {
    type Byte: Slot;
    fn input(&self, offset: usize) -> &[u8];
    /// Give the decoder the largest disjoint output prefix.
    fn split(&mut self, offset: usize) -> (&[u8], &mut [Self::Byte]);
    fn produced(&self, count: usize) -> &[u8];
}

pub trait Window {
    type Byte: Slot;
    fn history(&self, have: usize) -> &[u8];
    fn reserve(&mut self, size: u32) -> Option<&mut [Self::Byte]>;
}

pub enum Update<'a> {
    Cursors(&'a Progress, bool),
    Totals(&'a Progress, usize, i32),
}

impl Inflate {
    pub fn update_window(&mut self, window: &mut impl Window, data: &[u8]) -> i32 {
        let Some(bytes) = window.reserve(1 << self.wbits) else {
            self.mode = Mode::Mem;
            return MEM_ERROR;
        };
        self.append_history(bytes, data);
        OK
    }

    pub fn process(
        &mut self,
        io: &mut impl Buffers,
        history: &mut impl Window,
        flush: i32,
        room: usize,
        header: impl FnMut(Header<'_>),
        mut publish: impl FnMut(Update<'_>),
    ) -> i32 {
        match self.mode {
            Mode::Mem => return MEM_ERROR,
            Mode::Sync => return STREAM_ERROR,
            _ => {}
        }
        let window = history.history(self.whave as usize);
        let mut p = self.header(io.input(0), header);
        loop {
            let start = p.read;
            let (input, output) = io.split(start);
            let capacity = output.len();
            p.read = 0;
            p = self.decode::<false>(input, output, window, flush, p);
            p.read += start;
            if capacity == room
                || p.read == start
                || p.written != capacity
                || !matches!(self.mode, Mode::Match | Mode::Copy | Mode::Lit)
            {
                break;
            }
        }

        let produced = io.produced(p.written);
        let checked_output = self.mode == Mode::Check && self.bits >= 32;
        if checked_output {
            self.checksum(produced, &mut p);
        }
        if checked_output || self.mode == Mode::Length {
            let start = p.read;

            let rest = io.input(start);
            p.read = 0;
            self.trailer(rest, &mut p);
            p.read += start;
        }
        publish(Update::Cursors(&p, checked_output));
        if self.mode == Mode::Dict {
            return NEED_DICT;
        }
        let pending = if checked_output { &[][..] } else { produced };
        if (self.wsize != 0
            || (!pending.is_empty()
                && self.mode < Mode::Bad
                && (self.mode < Mode::Check || flush != 4)))
            && self.update_window(history, pending) != OK
        {
            return MEM_ERROR;
        }
        self.checksum(pending, &mut p);
        let kind = self.bits as i32
            + 64 * self.last as i32
            + 128 * i32::from(self.mode == Mode::Type)
            + 256 * i32::from(matches!(self.mode, Mode::LenStart | Mode::CopyStart));
        publish(Update::Totals(&p, pending.len(), kind));
        match self.mode {
            Mode::Done => END,
            Mode::Bad => DATA_ERROR,
            _ if flush == 4 || (p.read == 0 && pending.is_empty()) => BUFFER_ERROR,
            _ => OK,
        }
    }

    pub fn synchronize(
        &mut self,
        len: usize,
        mut data: impl FnMut(usize, usize, &mut Self) -> usize,
    ) -> (usize, i32) {
        if len == 0 && self.bits < 8 {
            return (0, BUFFER_ERROR);
        }
        let mut used = 0;
        loop {
            used += data(used, (len - used).min(isize::MAX as usize), self);
            if self.have == 4 || used == len {
                break;
            }
        }
        if self.have != 4 {
            return (used, DATA_ERROR);
        }
        let flags = self.flags;
        self.wrap = if flags == -1 { 0 } else { self.wrap & !4 };
        self.reset(false);
        self.flags = flags;
        self.mode = Mode::Type;
        (used, OK)
    }
}

/// Callbacks retain the input buffer until the next pull. The output
/// window doubles as match history and survives each push.
pub trait Callbacks {
    type Byte: Slot;
    fn pull(&mut self) -> Option<u32>;
    fn buffers(&mut self, n: usize) -> (&[u8], &mut [Self::Byte]);
    fn advance(&mut self, progress: &Progress, available: u32);
    fn push(&mut self, count: u32) -> Option<bool>;
    fn finish(&mut self, remaining: u32);
}

impl Inflate {
    pub fn back(&mut self, mut have: u32, io: &mut impl Callbacks) -> i32 {
        let size = self.wsize as usize;
        self.reset(true);
        self.mode = Mode::TypeDo;
        self.whave = 0;
        let mut written = 0;
        let mut need_input = have == 0;
        let mut rc = loop {
            if need_input {
                let Some(count) = io.pull() else {
                    break STREAM_ERROR;
                };
                have = count;
                if have == 0 {
                    break BUFFER_ERROR;
                }
            }
            let (src, dst) = io.buffers((have as usize).min(isize::MAX as usize));
            let result = self.decode::<true>(
                src,
                dst,
                &[],
                0,
                Progress {
                    written,
                    ..Progress::default()
                },
            );

            io.advance(&result, have);
            have -= result.read as u32;
            written = result.written;
            if self.mode == Mode::Done {
                break 1;
            }
            if self.mode == Mode::Bad {
                break DATA_ERROR;
            }
            // Stored blocks pull before requesting room. Literals and matches
            // have already consumed their codes and need room first.
            if written == size
                && (matches!(self.mode, Mode::Lit | Mode::Match)
                    || (self.mode == Mode::Copy && have != 0))
            {
                written = 0;
                self.whave = self.wsize;

                match io.push(self.wsize) {
                    None => break STREAM_ERROR,
                    Some(false) => break BUFFER_ERROR,
                    Some(true) => need_input = false,
                }
            } else {
                need_input = have == 0;
            }
        };
        if written != 0 {
            let Some(ok) = io.push(written as u32) else {
                return STREAM_ERROR;
            };
            if !ok && rc == END {
                rc = BUFFER_ERROR;
            }
        }
        io.finish(have);
        rc
    }
}

impl Inflate {
    pub fn reset_result(&self) -> Reset {
        Reset {
            kind: 0,
            check: (self.wrap != 0).then_some((self.wrap & 1) as u32),
        }
    }
    pub fn configure(&mut self, bits: i32, discard: impl FnOnce()) -> Result<Reset, i32> {
        let (wrap, width) = super::window_config(bits).ok_or(STREAM_ERROR)?;
        if self.wbits != width {
            discard();
        }
        self.wbits = width;
        self.wrap = wrap;
        self.reset(false);
        Ok(self.reset_result())
    }
    pub fn validate(&mut self, check: bool) {
        if check && self.wrap != 0 {
            self.wrap |= 4;
        } else {
            self.wrap &= !4;
        }
    }
    pub fn undermine(&mut self) -> i32 {
        self.sane = 1;
        DATA_ERROR
    }
    pub fn sync_point(&self) -> bool {
        self.mode == Mode::Stored && self.bits == 0
    }
    pub fn accepts_header(&self) -> bool {
        self.wrap & 2 != 0
    }

    pub fn set_dictionary(&mut self, window: &mut impl Window, dict: &impl Dictionary) -> i32 {
        if self.wrap != 0 && self.mode != Mode::Dict {
            return STREAM_ERROR;
        }
        if self.mode == Mode::Dict && core::ffi::c_ulong::from(dict.id(1)) != self.check {
            return DATA_ERROR;
        }
        let rc = self.update_window(window, dict.suffix(1 << self.wbits));
        if rc == OK {
            self.havedict = 1;
        }
        rc
    }
    pub fn dictionary(&self, window: &[u8], mut write: impl FnMut(usize, &[u8])) {
        let (prefix, suffix) = window.split_at(self.wnext as usize);
        if !suffix.is_empty() {
            write(0, suffix);
        }
        if !prefix.is_empty() {
            write(suffix.len(), prefix);
        }
    }

    pub fn copy<T: Copy>(
        &self,
        size: u32,
        has_window: bool,
        mut alloc: impl FnMut(u32, u32) -> Option<T>,
        free: impl FnOnce(T),
        publish: impl FnOnce(T, Option<T>),
    ) -> i32 {
        let Some(record) = alloc(1, size) else {
            return MEM_ERROR;
        };
        let window = if has_window {
            let Some(window) = alloc(1 << self.wbits, 1) else {
                free(record);
                return MEM_ERROR;
            };
            Some(window)
        } else {
            None
        };
        publish(record, window);
        OK
    }
}

pub struct BackConfig(u32);
impl BackConfig {
    pub fn new(bits: i32) -> Option<Self> {
        (8..=15).contains(&bits).then_some(Self(bits as u32))
    }
    pub fn configure(self, d: &mut Inflate) {
        d.wbits = self.0;
        d.wsize = 1 << self.0;
        d.dmax = 32768;
        d.sane = 1;
    }
}
