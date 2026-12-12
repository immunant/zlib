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
    pub name: bool,
    pub comment: bool,
}

pub trait Buffers {
    /// Read only as far as the current pending buffer can accept. This
    /// avoids rescanning a long string on every short-output call.
    fn string_byte(&self, comment: bool, index: usize) -> u8;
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
    pub control: &'a mut Control,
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
        match self.control.wrap {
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
            self.control.pending =
                self.encoder
                    .flush_bits(self.buf, self.control.pending as usize) as c_ulong;
        }
        let n = self.control.pending.min(self.room.into()) as usize;
        let start = self.control.pending_out;
        self.io.write(&self.buf[start..start + n]);
        self.room -= n as u32;
        self.control.pending -= n as c_ulong;
        self.control.pending_out = if self.control.pending == 0 {
            0
        } else {
            start + n
        };
        self.control.pending == 0
    }

    fn append(&mut self, data: &[u8]) {
        let i = self.control.pending as usize;
        self.buf[i..i + data.len()].copy_from_slice(data);
        self.control.pending += data.len() as c_ulong;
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
        if self.control.status == INIT {
            self.control.status = BUSY;
            if self.control.wrap == 0 {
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
                ((8 + ((self.control.w_bits - 8) << 4)) << 8) | (flags << 6) | ((dict as u32) << 5);
            head += 31 - head % 31;
            self.append(&(head as u16).to_be_bytes());
            if dict {
                self.append(&(self.check as u32).to_be_bytes());
            }
            self.check = 1;
            return self.drain();
        }

        let Some(h) = header else {
            if self.control.status != GZIP {
                return false;
            }
            self.check = 0;
            self.append(&[31, 139, 8, 0, 0, 0, 0, 0, xflags, OS]);
            self.control.status = BUSY;
            return self.drain();
        };
        if self.control.status == GZIP {
            self.check = 0;
            let flags = u8::from(h.text)
                | (u8::from(h.hcrc) << 1)
                | (u8::from(h.extra.is_some()) << 2)
                | (u8::from(h.name) << 3)
                | (u8::from(h.comment) << 4);
            self.append(&[31, 139, 8, flags]);
            self.append(&h.time.to_le_bytes());
            self.append(&[xflags, h.os]);
            if let Some(extra) = h.extra {
                self.append(&(extra.len() as u16).to_le_bytes());
            }
            if h.hcrc {
                self.check = crc::update(0, &self.buf[..self.control.pending as usize]).into();
            }
            self.control.gzindex = 0;
            self.control.status = EXTRA;
        }
        while self.control.status != HCRC {
            let (present, next) = match self.control.status {
                EXTRA => (h.extra.is_some(), NAME),
                NAME => (h.name, COMMENT),
                _ => (h.comment, HCRC),
            };
            if present {
                loop {
                    let i = self.control.gzindex as usize;
                    let start = self.control.pending as usize;
                    let space = self.buf.len() - start;
                    let done = if self.control.status == EXTRA {
                        let bytes = h.extra.unwrap_or_default();
                        let left = bytes.len().saturating_sub(i);
                        let n = left.min(space);
                        if n != 0 {
                            self.append(&bytes[i..i + n]);
                        }
                        n == left
                    } else {
                        let mut done = false;
                        for j in 0..space {
                            let byte = self.io.string_byte(self.control.status == COMMENT, i + j);
                            self.buf[start + j] = byte;
                            self.control.pending += 1;
                            if byte == 0 {
                                done = true;
                                break;
                            }
                        }
                        done
                    };
                    let end = self.control.pending as usize;
                    self.control.gzindex += (end - start) as c_ulong;
                    if h.hcrc && end > start {
                        self.check = crc::update(self.check as u32, &self.buf[start..end]).into();
                    }
                    if done {
                        break;
                    }
                    if !self.drain() {
                        return false;
                    }
                }
            }
            self.control.gzindex = 0;
            self.control.status = next;
        }
        if h.hcrc {
            if self.control.pending as usize + 2 > self.buf.len() && !self.drain() {
                return false;
            }
            self.append(&(self.check as u16).to_le_bytes());
            self.check = 0;
        }
        self.control.status = BUSY;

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
            let n = used.min(self.control.w_size) as usize;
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
        self.control.pending = pending as c_ulong;
        if pending != 0 {
            self.drain();
        }
        if last {
            self.encoder.bi_used = 8;
            self.control.status = FINISH;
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
                self.control.pending = pending as c_ulong;
                self.drain();
                if self.room == 0 {
                    if step == Step::Last {
                        self.control.status = FINISH;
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
        let old = self.control.last_flush;
        self.control.last_flush = flush;
        let rank = |f: i32| if f == 5 { 1 } else { 2 * f };
        if self.control.pending != 0 {
            self.drain();
            if self.room == 0 {
                self.control.last_flush = -1;
                return OK;
            }
        } else if self.available == 0 && rank(flush) <= rank(old) && flush != 4 {
            return BUFFER_ERROR;
        }
        if self.control.status == FINISH && self.available != 0 {
            return BUFFER_ERROR;
        }
        if self.control.status < BUSY && !self.header(header()) {
            self.control.last_flush = -1;
            return OK;
        }
        if self.available != 0
            || self.encoder.lookahead != 0
            || (flush != 0 && self.control.status != FINISH)
        {
            match self.compress(flush) {
                Step::Input | Step::Full => {
                    if self.room == 0 {
                        self.control.last_flush = -1;
                    }
                    return OK;
                }
                Step::Last => self.control.status = FINISH,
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
                    self.control.pending = pending as c_ulong;
                    self.drain();
                    if self.room == 0 {
                        self.control.last_flush = -1;
                        return OK;
                    }
                }
            }
        }
        if flush != 4 {
            return OK;
        }
        if self.control.wrap <= 0 {
            return 1;
        }

        let (check, len) = (self.check as u32, self.total_in as u32);
        if self.control.wrap == 2 {
            self.append(&check.to_le_bytes());
            self.append(&len.to_le_bytes());
        } else {
            self.append(&check.to_be_bytes());
        }
        self.control.wrap = -self.control.wrap;
        i32::from(self.drain())
    }
}

pub fn valid_status(status: i32) -> bool {
    matches!(
        status,
        INIT | GZIP | EXTRA | NAME | COMMENT | HCRC | BUSY | FINISH
    )
}

pub fn validate(
    status: i32,
    flush: i32,
    cursors: impl FnOnce() -> (bool, u32),
) -> Result<(), (i32, bool)> {
    if !(0..=5).contains(&flush) {
        return Err((STREAM_ERROR, false));
    }
    let (valid, room) = cursors();
    if !valid || (status == FINISH && flush != 4) {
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

// Keep logical state separate from the owner and buffer addresses. Native
// counter widths preserve the reference's rollover and allocation sizes.
#[repr(C)]
#[derive(Default)]
pub struct Control {
    pub status: i32,
    pub pending_buf_size: c_ulong,
    pub pending_out: usize,
    pub pending: c_ulong,
    pub wrap: i32,
    pub gzindex: c_ulong,
    pub last_flush: i32,
    pub w_size: u32,
    pub w_bits: u32,
    pub initialized: c_ulong,
}

impl Control {
    pub fn configure(&mut self, e: &mut Encoder, config: &super::Config) {
        self.status = INIT;
        self.wrap = config.wrap;
        self.w_bits = config.width;
        self.w_size = 1 << config.width;
        e.configure(config);
        self.pending_buf_size = (e.lit_bufsize * 4).into();
    }

    pub fn reset(&mut self, e: &mut Encoder, keep: bool, clear: impl FnOnce(usize)) -> Reset {
        self.pending = 0;
        self.pending_out = 0;
        self.wrap = self.wrap.abs();
        self.status = if self.wrap == 2 { GZIP } else { INIT };
        self.last_flush = -2;
        e.reset(keep);
        if !keep {
            clear(e.hash_size as usize);
        }
        Reset {
            check: Some(u32::from(self.wrap != 2)),
            kind: 2,
        }
    }

    pub fn end_status(&self) -> i32 {
        if self.status == BUSY { DATA_ERROR } else { OK }
    }
    pub fn header(&self) -> bool {
        self.wrap == 2
    }

    pub fn prime(
        &mut self,
        e: &mut Encoder,
        bits: i32,
        value: i32,
        bytes: &mut [u8; 2],
    ) -> Result<usize, i32> {
        let start = self.pending as usize;
        if !(0..=16).contains(&bits)
            || self.pending_out + 2 > e.sym_offset
            || self.pending_out + start + (e.bi_valid + bits) as usize / 8
                > self.pending_buf_size as usize
        {
            return Err(BUFFER_ERROR);
        }
        let n = e.prime(bytes, bits as u16, value as u16);
        self.pending += n as c_ulong;
        Ok(n)
    }

    pub fn set_dictionary(
        &self,
        e: &mut Encoder,
        mut storage: impl Storage,
        dict: &impl Dictionary,
        check: c_ulong,
    ) -> Result<(c_ulong, usize), i32> {
        if self.wrap == 2 || (self.wrap == 1 && self.status != INIT) || e.lookahead != 0 {
            return Err(STREAM_ERROR);
        }
        let check = if self.wrap == 1 {
            dict.id(check as u32).into()
        } else {
            check
        };
        let data = dict.suffix(self.w_size);
        let mut h = storage.history(e, data.len());
        e.dictionary(&mut h, data, self.wrap == 0);
        Ok((check, data.len()))
    }

    pub fn dictionary(&self, e: &Encoder) -> core::ops::Range<usize> {
        let end = e.strstart + e.lookahead;
        end.saturating_sub(self.w_size) as usize..end as usize
    }
}

impl Encoder {
    pub fn tune(&mut self, good: i32, lazy: i32, nice: i32, chain: i32) {
        self.good_match = good as u32;
        self.max_lazy_match = lazy as u32;
        self.nice_match = nice;
        self.max_chain_length = chain as u32;
    }

    pub fn history_prefix(&self, width: usize, incoming: usize) -> usize {
        let end = (self.strstart + self.lookahead) as usize;
        (end + incoming.min(width * 2) + 258)
            .min(width * 2)
            .max(self.high_water as usize)
    }
}

/// All four requests run even on failure. A failed copy leaves the
/// source's message alone, while initial setup publishes MEM_ERROR.
pub fn reserve<T: Copy>(
    sizes: [(u32, u32); 4],
    copy: bool,
    request: impl FnMut(u32, u32) -> Option<T>,
    attach: impl FnOnce([Option<T>; 4]),
    failed: impl FnOnce(i32, i32),
    release: impl FnMut(T),
) -> Result<(), i32> {
    let regions = acquire(sizes, request);
    attach(regions);
    if regions.iter().all(Option::is_some) {
        return Ok(());
    }
    if !copy {
        failed(FINISH, MEM_ERROR);
    }
    release_all(regions, release);
    Err(MEM_ERROR)
}

/// A change in compression algorithm first closes the current block.
/// C ignores a buffer error if the entire block has nevertheless drained.
pub fn change<'a, H: Storage>(
    parameters: Option<(i32, bool)>,
    strategy: i32,
    flush: impl FnOnce(i32) -> i32,
    borrow: impl FnOnce(bool) -> Option<(&'a mut Encoder, H, u32)>,
) -> i32 {
    let Some((level, required)) = parameters else {
        return STREAM_ERROR;
    };
    if required && flush(5) == STREAM_ERROR {
        return STREAM_ERROR;
    }
    let Some((e, regions, available)) = borrow(required) else {
        return STREAM_ERROR;
    };
    if required
        && (available != 0 || (e.strstart + e.lookahead) as core::ffi::c_long != e.block_start)
    {
        return BUFFER_ERROR;
    }
    e.apply(level, strategy, regions);
    OK
}
