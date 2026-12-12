//! Streaming encoder. Input and output may overlap, so each borrow ends
//! before the next write. History belongs to separate private storage.
use super::{Encoder, encode::Step, history::History};
use crate::{adler, crc, stream::*};
use core::ffi::c_ulong;
pub const INIT: i32 = 42;
pub const GZIP: i32 = 57;
pub const BUSY: i32 = 113;
pub const FINISH: i32 = 666;

const OS: u8 = if cfg!(windows) {
    10
} else if cfg!(target_vendor = "apple") {
    19
} else {
    3
};
const EXTRA: i32 = 69;
const NAME: i32 = 73;
const COMMENT: i32 = 91;
const HCRC: i32 = 103;

pub struct Header<'a> {
    pub text: bool,
    pub hcrc: bool,
    pub time: u32,
    pub os: u8,
    pub extra: Option<&'a [u8]>,
    pub name: Option<&'a [u8]>,
    pub comment: Option<&'a [u8]>,
}

pub trait Buffers {
    fn input(&self, n: usize) -> &[u8];
    fn suffix(&self, n: usize) -> &[u8];
    fn advance(&mut self, n: usize, copy: bool);
    fn write(&mut self, data: &[u8]);
}

pub trait Storage {
    fn history(&mut self, e: &mut Encoder, incoming: usize) -> History<'_>;
}

pub struct Driver<'a, B, H> {
    pub encoder: &'a mut Encoder,
    pub buf: &'a mut [u8],
    pub io: B,
    pub storage: H,
    pub status: i32,
    pub wrap: i32,
    pub last_flush: i32,
    pub w_size: u32,
    pub w_bits: u32,
    pub gzindex: c_ulong,
    pub pending: c_ulong,
    pub pending_out: usize,
    pub check: c_ulong,
    pub total_in: c_ulong,
    pub data_type: i32,
    pub room: u32,
    pub available: u32,
}

impl<B: Buffers, H: Storage> Driver<'_, B, H> {
    fn consume(&mut self, n: usize, copy: bool) {
        if n == 0 {
            return;
        }
        let data = self.io.input(n);
        match self.wrap {
            1 => self.check = adler::update(self.check as u32, data).into(),
            2 => self.check = crc::update(self.check as u32, data).into(),
            _ => {}
        }
        self.io.advance(n, copy);
        self.available -= n as u32;
        self.total_in = self.total_in.wrapping_add(n as c_ulong);
    }

    fn drain(&mut self) -> bool {
        if self.encoder.bi_valid >= 8 {
            self.pending = self.encoder.flush_bits(self.buf, self.pending as usize) as c_ulong;
        }
        let n = self.pending.min(self.room.into()) as usize;
        let start = self.pending_out;
        self.io.write(&self.buf[start..start + n]);
        self.room -= n as u32;
        self.pending -= n as c_ulong;
        self.pending_out = if self.pending == 0 { 0 } else { start + n };
        self.pending == 0
    }

    fn append(&mut self, data: &[u8]) {
        let i = self.pending as usize;
        self.buf[i..i + data.len()].copy_from_slice(data);
        self.pending += data.len() as c_ulong;
    }

    fn header(&mut self, header: Option<Header<'_>>) -> bool {
        let level = self.encoder.level;
        let fast = level < 2 || self.encoder.strategy >= 2;
        let xflags = if level == 9 {
            2
        } else if fast {
            4
        } else {
            0
        };
        if self.status == INIT {
            self.status = BUSY;
            if self.wrap == 0 {
                return true;
            }
            let flags = if fast {
                0
            } else if level < 6 {
                1
            } else if level == 6 {
                2
            } else {
                3
            };
            let dict = self.encoder.strstart != 0;
            let mut head =
                ((8 + ((self.w_bits - 8) << 4)) << 8) | (flags << 6) | ((dict as u32) << 5);
            head += 31 - head % 31;
            self.append(&(head as u16).to_be_bytes());
            if dict {
                self.append(&(self.check as u32).to_be_bytes());
            }
            self.check = 1;
            return self.drain();
        }

        let Some(h) = header else {
            if self.status != GZIP {
                return false;
            }
            self.check = 0;
            self.append(&[31, 139, 8, 0, 0, 0, 0, 0, xflags, OS]);
            self.status = BUSY;
            return self.drain();
        };
        if self.status == GZIP {
            self.check = 0;
            let flags = u8::from(h.text)
                | (u8::from(h.hcrc) << 1)
                | (u8::from(h.extra.is_some()) << 2)
                | (u8::from(h.name.is_some()) << 3)
                | (u8::from(h.comment.is_some()) << 4);
            self.append(&[31, 139, 8, flags]);
            self.append(&h.time.to_le_bytes());
            self.append(&[xflags, h.os]);
            if let Some(extra) = h.extra {
                self.append(&(extra.len() as u16).to_le_bytes());
            }
            if h.hcrc {
                self.check = crc::update(0, &self.buf[..self.pending as usize]).into();
            }
            self.gzindex = 0;
            self.status = EXTRA;
        }
        while self.status != HCRC {
            let (src, next) = match self.status {
                EXTRA => (h.extra, NAME),
                NAME => (h.name, COMMENT),
                _ => (h.comment, HCRC),
            };
            if let Some(bytes) = src {
                while (self.gzindex as usize) < bytes.len() {
                    let i = self.gzindex as usize;
                    let n = (self.buf.len() - self.pending as usize).min(bytes.len() - i);
                    let data = &bytes[i..i + n];
                    self.append(data);
                    self.gzindex += n as c_ulong;
                    if h.hcrc {
                        self.check = crc::update(self.check as u32, data).into();
                    }
                    if i + n < bytes.len() && !self.drain() {
                        return false;
                    }
                }
            }
            self.gzindex = 0;
            self.status = next;
        }
        if h.hcrc {
            if self.pending as usize + 2 > self.buf.len() && !self.drain() {
                return false;
            }
            self.append(&(self.check as u16).to_le_bytes());
            self.check = 0;
        }
        self.status = BUSY;

        self.drain()
    }

    fn stored(&mut self, flush: i32) -> Step {
        let initial = self.available;
        let mut last = false;
        while !last {
            let h = self.storage.history(self.encoder, 0);
            let Some((head, old, new, end)) =
                self.encoder
                    .direct(&h, self.buf, self.available, self.room, flush)
            else {
                break;
            };
            last = end;
            self.io.write(&self.buf[..head]);
            if old != 0 {
                let start = self.encoder.block_start as usize;
                self.io.write(&h.window[start..start + old]);
                self.encoder.block_start += old as core::ffi::c_long;
            }
            self.consume(new, true);
            self.room -= (head + old + new) as u32;
        }
        let used = initial - self.available;
        if used != 0 {
            let n = used.min(self.w_size) as usize;
            let mut h = self.storage.history(self.encoder, n);
            self.encoder.remember(&mut h, self.io.suffix(n));
        }
        if last {
            self.encoder.bi_used = 8;
            return Step::Last;
        }
        let e = &self.encoder;
        if flush != 0
            && flush != 4
            && self.available == 0
            && e.block_start == e.strstart as core::ffi::c_long
        {
            return Step::Done;
        }
        let n = self.available.min(65537) as usize;

        let mut h = self.storage.history(self.encoder, n);
        let (read, pending, last) =
            self.encoder
                .buffered(&mut h, self.buf, self.io.input(n), flush);
        self.consume(read, false);
        self.pending = pending as c_ulong;
        if pending != 0 {
            self.drain();
        }
        if last {
            self.encoder.bi_used = 8;
            self.status = FINISH;
        }

        Step::Input
    }

    fn compress(&mut self, flush: i32) -> Step {
        if self.encoder.level == 0 {
            return self.stored(flush);
        }
        loop {
            let n = self.available as usize;
            let size = n.min(isize::MAX as usize);

            let (read, step, pending) = {
                let input = self.io.input(size);
                let e = &mut self.encoder;
                let mut h = self.storage.history(e, size);
                let (read, step) =
                    e.encode(&mut h, self.buf, input, if n == size { flush } else { 0 });
                let pending = if step == Step::Input || (step == Step::Done && e.sym_next == 0) {
                    0
                } else {
                    e.emit(&h, self.buf, step == Step::Last, &mut self.data_type)
                };
                (read, step, pending)
            };
            self.consume(read, false);
            if step == Step::Input && size < n {
                continue;
            }
            if pending != 0 {
                self.pending = pending as c_ulong;
                self.drain();
                if self.room == 0 {
                    if step == Step::Last {
                        self.status = FINISH;
                    }
                    return Step::Input;
                }
            }
            if step != Step::Full {
                return step;
            }
        }
    }

    pub fn run<'h>(&mut self, flush: i32, header: impl FnOnce() -> Option<Header<'h>>) -> i32 {
        let old = self.last_flush;
        self.last_flush = flush;
        let rank = |f: i32| if f == 5 { 1 } else { 2 * f };
        if self.pending != 0 {
            self.drain();
            if self.room == 0 {
                self.last_flush = -1;
                return OK;
            }
        } else if self.available == 0 && rank(flush) <= rank(old) && flush != 4 {
            return BUFFER_ERROR;
        }
        if self.status == FINISH && self.available != 0 {
            return BUFFER_ERROR;
        }
        if self.status < BUSY && !self.header(header()) {
            self.last_flush = -1;
            return OK;
        }
        if self.available != 0
            || self.encoder.lookahead != 0
            || (flush != 0 && self.status != FINISH)
        {
            match self.compress(flush) {
                Step::Input | Step::Full => {
                    if self.room == 0 {
                        self.last_flush = -1;
                    }
                    return OK;
                }
                Step::Last => self.status = FINISH,
                Step::Done => {
                    let e = &mut self.encoder;
                    let pending = match flush {
                        1 => e.align(self.buf, 0),
                        5 => 0,
                        _ => e.stored(self.buf, 0, &[], false),
                    };
                    if flush == 3 {
                        self.storage.history(e, 0).head.fill(0);
                        e.slid = 0;
                        if e.lookahead == 0 {
                            e.strstart = 0;
                            e.block_start = 0;
                            e.insert = 0;
                        }
                    }
                    self.pending = pending as c_ulong;
                    self.drain();
                    if self.room == 0 {
                        self.last_flush = -1;
                        return OK;
                    }
                }
            }
        }
        if flush != 4 {
            return OK;
        }
        if self.wrap <= 0 {
            return 1;
        }

        let (check, len) = (self.check as u32, self.total_in as u32);
        if self.wrap == 2 {
            self.append(&check.to_le_bytes());
            self.append(&len.to_le_bytes());
        } else {
            self.append(&check.to_be_bytes());
        }
        self.wrap = -self.wrap;
        i32::from(self.drain())
    }
}

pub fn valid_status(status: i32) -> bool {
    matches!(
        status,
        INIT | GZIP | EXTRA | NAME | COMMENT | HCRC | BUSY | FINISH
    )
}

pub fn validate(status: i32, flush: i32, valid: bool, room: u32) -> Result<(), (i32, bool)> {
    if !(0..=5).contains(&flush) {
        Err((STREAM_ERROR, false))
    } else if !valid || (status == FINISH && flush != 4) {
        Err((STREAM_ERROR, true))
    } else if room == 0 {
        Err((BUFFER_ERROR, true))
    } else {
        Ok(())
    }
}

impl Encoder {
    pub fn overlay(&self, capacity: usize, available: u32, custom: bool, status: i32) -> usize {
        // Reserve three bytes per token plus framing and alignment slack.
        let input = (available as usize).min(capacity);
        if custom && status < BUSY {
            capacity
        } else if self.level == 0 {
            (self.strstart as usize).saturating_sub(self.block_start as usize) + input + 64
        } else {
            self.sym_offset + self.sym_next as usize + 3 * (input + self.lookahead as usize) + 64
        }
    }

    pub fn wrapper_size(
        &self,
        wrap: i32,
        fields: impl FnOnce() -> (Option<u32>, usize, usize, bool),
    ) -> usize {
        match wrap.abs() {
            0 => 0,
            1 => {
                if self.strstart != 0 {
                    10
                } else {
                    6
                }
            }
            _ => {
                let (extra, name, comment, crc) = fields();
                18usize
                    .wrapping_add(extra.map_or(0, |n| n.wrapping_add(2) as usize))
                    .wrapping_add(name)
                    .wrapping_add(comment)
                    .wrapping_add(2 * usize::from(crc))
            }
        }
    }

    pub fn dictionary_size(&self, wrap: i32, status: i32, width: u32, len: u32) -> Option<usize> {
        (wrap != 2 && (wrap != 1 || status == INIT) && self.lookahead == 0)
            .then_some(len.min(width) as usize)
    }

    pub fn parameters(&self, last_flush: i32, level: i32, strategy: i32) -> Option<(i32, bool)> {
        let level = if level == -1 { 6 } else { level };
        if !(0..=9).contains(&level) || !(0..=4).contains(&strategy) {
            return None;
        }
        Some((
            level,
            last_flush != -2 && self.changes_algorithm(level, strategy),
        ))
    }

    pub fn apply(&mut self, level: i32, strategy: i32, mut regions: impl Storage) {
        if self.level != level {
            if self.level == 0 && self.matches != 0 {
                let mut h = regions.history(self, 0);
                if self.matches == 1 {
                    h.slide_hash();
                    self.slid = 1;
                } else {
                    h.head.fill(0);
                    self.slid = 0;
                }
                self.matches = 0;
            }
            self.set_level(level);
        }
        self.strategy = strategy;
    }
}
