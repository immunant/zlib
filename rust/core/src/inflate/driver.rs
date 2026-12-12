//! Inflate call sequencing, including partial output and history allocation.
use super::{
    Inflate, Mode,
    decode::{Header, Progress},
};
use crate::stream::*;
use core::mem::MaybeUninit;

pub trait Buffers {
    fn input(&self, offset: usize) -> &[u8];
    /// Give the decoder the largest disjoint output prefix.
    fn split(&mut self, offset: usize) -> (&[u8], &mut [MaybeUninit<u8>]);
    fn produced(&self, count: usize) -> &[u8];
}

pub trait Window {
    fn history(&self, have: usize) -> &[u8];
    fn reserve(&mut self, size: u32) -> Option<&mut [MaybeUninit<u8>]>;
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
    fn pull(&mut self) -> Option<u32>;
    fn buffers(&mut self, n: usize) -> (&[u8], &mut [MaybeUninit<u8>]);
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
