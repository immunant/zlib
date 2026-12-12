//! Streaming DEFLATE state machine adapted from inflate.c.
use super::{
    Code, Inflate, Mode, Slot,
    tables::{self, Alphabet, FIXED},
};
use crate::{adler, crc};
use core::ffi::{CStr, c_ulong};

const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];
const FIXED_OFFSET: usize = usize::MAX;

pub enum Header<'a> {
    NotGzip,
    Text(i32),
    Time(u32),
    Os(u8, u8),
    ExtraLength(u32),
    Absent(Mode),
    Field(Mode, u32, &'a [u8]),
    Done(i32),
}

#[derive(Default)]
pub struct Progress {
    pub read: usize,
    pub written: usize,
    pub message: Option<&'static CStr>,
    pub adler: Option<u32>,
    // inflateBack exposes the last inflate_fast cursors to callbacks.
    pub fast_exit: Option<(usize, usize)>,
}

fn write(dst: &mut [impl Slot], src: &[u8]) {
    for (slot, &byte) in dst.iter_mut().zip(src) {
        slot.store(byte);
    }
}

// All source bytes are either in the initialized window or the prefix of
// output produced by this call. A match can repeat its own prefix.
#[inline]
fn copy_match<const BACK: bool>(
    state: &Inflate,
    out: &mut [impl Slot],
    mut pos: usize,
    mut distance: usize,
    mut len: usize,
    window: &[u8],
) -> bool {
    let next = state.wnext as usize;
    if BACK && distance > pos {
        // The callback buffer is also the window. Its suffix is valid only
        // after the first full buffer has been delivered. Never borrow it
        // separately from output. A distance larger than the window is
        // possible in the reference fast path for a small caller window.
        if distance - pos > state.whave as usize {
            return false;
        }
        if distance > out.len() {
            distance -= out.len();
        } else {
            let back = distance - pos;
            let start = out.len() - back;
            let n = len.min(back);
            out.copy_within(start..start + n, pos);
            pos += n;
            len -= n;
        }
    } else if distance > pos {
        let mut back = distance - pos;
        if back > window.len() {
            return false;
        }
        while back != 0 && len != 0 {
            let start = if back > next {
                window.len() - (back - next)
            } else {
                next - back
            };
            let n = len.min(back).min(window.len() - start);
            write(&mut out[pos..pos + n], &window[start..start + n]);
            pos += n;
            len -= n;
            back -= n;
        }
    }
    if len != 0 {
        let from = pos - distance;
        let mut span = distance;
        while len > span {
            out.copy_within(from..from + span, pos);
            pos += span;
            len -= span;
            span *= 2;
        }
        out.copy_within(from..from + len, pos);
    }
    true
}

impl Inflate {
    #[inline]
    fn need(&mut self, data: &[u8], at: &mut usize, count: u32) -> bool {
        while self.bits < count {
            let Some(&byte) = data.get(*at) else {
                return false;
            };
            self.hold |= (byte as c_ulong) << self.bits;
            *at += 1;
            self.bits += 8;
        }
        true
    }

    #[inline]
    fn take(&mut self, n: u32) -> u32 {
        let value = self.hold as u32 & ((1u32 << n) - 1);
        self.bits -= n;
        self.hold >>= n;
        value
    }

    fn clear_bits(&mut self) {
        self.hold = 0;
        self.bits = 0;
    }

    fn header_crc(&mut self, data: &[u8]) {
        if self.flags & 512 != 0 && self.wrap & 4 != 0 {
            self.check = crc::update(self.check as u32, data) as c_ulong;
        }
    }

    fn header_word(&mut self, n: usize) {
        self.header_crc(&self.hold.to_le_bytes()[..n]);
        self.clear_bits();
    }

    #[inline]
    fn tree(&self) -> &[Code] {
        if self.lencode == FIXED_OFFSET {
            &FIXED
        } else {
            &self.codes
        }
    }

    // Inspect both levels before consuming any bits. At an input boundary
    // a shorter replicated entry can be complete with fewer than root bits.
    fn peek(&mut self, input: &[u8], at: &mut usize, base: usize, root: u32) -> Option<Code> {
        let mut skip = 0;
        let mut start = base;
        let mut width = root;
        loop {
            let index = (self.hold >> skip) as usize & ((1 << width) - 1);
            let mut code = self.tree()[start + index];
            let bits = skip + code.bits as u32;
            if bits > self.bits {
                if !self.need(input, at, self.bits + 1) {
                    return None;
                }
            } else if code.op != 0 && code.op < 16 {
                skip = bits;
                start = base + code.val as usize;
                width = code.op as u32;
            } else {
                code.bits = bits as u8;
                return Some(code);
            }
        }
    }

    pub fn checksum(&mut self, data: &[u8], p: &mut Progress) {
        self.total = self.total.wrapping_add(data.len() as c_ulong);
        if self.wrap & 4 != 0 && !data.is_empty() {
            let sum = if self.flags != 0 {
                crc::update(self.check as u32, data)
            } else {
                adler::update(self.check as u32, data)
            };
            self.check = sum as c_ulong;
            p.adler = Some(sum);
        }
    }

    /// Called after the output prefix is available for checksumming.
    pub fn trailer(&mut self, input: &[u8], p: &mut Progress) {
        if self.mode == Mode::Check {
            let sum = if self.flags != 0 {
                self.hold as u32
            } else {
                (self.hold as u32).swap_bytes()
            };
            if self.wrap & 4 != 0 && sum != self.check as u32 {
                p.message = Some(c"incorrect data check");
                self.mode = Mode::Bad;
                return;
            }
            self.clear_bits();
            self.mode = Mode::Length;
        }
        if self.flags != 0 {
            if !self.need(input, &mut p.read, 32) {
                return;
            }
            if self.wrap & 4 != 0 && self.hold as u32 != self.total as u32 {
                p.message = Some(c"incorrect length check");
                self.mode = Mode::Bad;
                return;
            }
            self.clear_bits();
        }
        self.mode = Mode::Done;
    }

    /// Consume the wrapper before borrowing output. A caller may use
    /// its output buffer as temporary storage for the gzip header.
    pub fn header(&mut self, input: &[u8], mut header: impl FnMut(Header<'_>)) -> Progress {
        use Mode::*;
        let mut p = Progress::default();
        if self.mode == Type {
            self.mode = TypeDo;
        }
        loop {
            macro_rules! need {
                ($bits:expr) => {
                    if !self.need(input, &mut p.read, $bits) {
                        break;
                    }
                };
            }
            macro_rules! bad {
                ($msg:expr) => {{
                    p.message = Some($msg);
                    self.mode = Bad;
                    break;
                }};
            }
            match self.mode {
                Head => {
                    if self.wrap == 0 {
                        self.mode = TypeDo;
                        continue;
                    }
                    need!(16);
                    if self.wrap & 2 != 0 && self.hold == 0x8b1f {
                        if self.wbits == 0 {
                            self.wbits = 15;
                        }
                        self.check = crc::update(0, &[31, 139]) as c_ulong;
                        self.clear_bits();
                        self.mode = Flags;
                        continue;
                    }
                    header(Header::NotGzip);
                    if self.wrap & 1 == 0
                        || !((self.hold & 255) * 256 + (self.hold >> 8)).is_multiple_of(31)
                    {
                        bad!(c"incorrect header check");
                    }
                    if self.hold & 15 != 8 {
                        bad!(c"unknown compression method");
                    }
                    self.take(4);
                    let width = (self.hold & 15) as u32 + 8;
                    if self.wbits == 0 {
                        self.wbits = width;
                    }
                    if width > 15 || width > self.wbits {
                        bad!(c"invalid window size");
                    }
                    self.dmax = 1 << width;
                    self.flags = 0;
                    self.check = 1;
                    p.adler = Some(1);
                    self.mode = if self.hold & 512 != 0 { DictId } else { Type };
                    self.clear_bits();
                }
                Flags => {
                    need!(16);
                    self.flags = self.hold as i32;
                    if self.flags & 255 != 8 {
                        bad!(c"unknown compression method");
                    }
                    if self.flags & 0xe000 != 0 {
                        bad!(c"unknown header flags set");
                    }
                    header(Header::Text(self.flags >> 8 & 1));
                    self.header_word(2);
                    self.mode = Time;
                }
                Time => {
                    need!(32);
                    header(Header::Time(self.hold as u32));
                    self.header_word(4);
                    self.mode = Os;
                }
                Os => {
                    need!(16);
                    header(Header::Os(self.hold as u8, (self.hold >> 8) as u8));
                    self.header_word(2);
                    self.mode = Exlen;
                }
                Exlen => {
                    if self.flags & 1024 != 0 {
                        need!(16);
                        self.length = self.hold as u32;
                        header(Header::ExtraLength(self.length));
                        self.header_word(2);
                    } else {
                        header(Header::Absent(Extra));
                        self.length = 0;
                    }
                    self.mode = Extra;
                }
                Extra => {
                    let n = (self.length as usize).min(input.len() - p.read);
                    if n != 0 {
                        let bytes = &input[p.read..p.read + n];
                        header(Header::Field(Extra, self.length, bytes));
                        self.header_crc(bytes);
                        self.length -= n as u32;
                        p.read += n;
                    }
                    if self.length != 0 {
                        break;
                    }
                    self.mode = Name;
                }
                Name | Comment => {
                    let mask = if self.mode == Name { 2048 } else { 4096 };
                    if self.flags & mask != 0 {
                        let bytes = &input[p.read..];
                        let end = bytes.iter().position(|&b| b == 0);
                        let n = end.map_or(bytes.len(), |i| i + 1);
                        header(Header::Field(self.mode, self.length, &bytes[..n]));
                        self.header_crc(&bytes[..n]);
                        p.read += n;
                        if end.is_none() {
                            self.length = self.length.saturating_add(n as u32);
                            break;
                        }
                    } else {
                        header(Header::Absent(self.mode));
                    }
                    self.length = 0;
                    self.mode = if self.mode == Name { Comment } else { Hcrc };
                }
                Hcrc => {
                    if self.flags & 512 != 0 {
                        need!(16);
                        if self.wrap & 4 != 0 && self.hold != self.check & 65535 {
                            bad!(c"header crc mismatch");
                        }
                        self.clear_bits();
                    }
                    header(Header::Done(self.flags >> 9 & 1));
                    self.check = 0;
                    p.adler = Some(0);
                    self.mode = Type;
                }
                DictId => {
                    need!(32);
                    self.check = (self.hold as u32).swap_bytes() as c_ulong;
                    p.adler = Some(self.check as u32);
                    self.clear_bits();
                    self.mode = Dict;
                }
                Dict => {
                    if self.havedict == 0 {
                        break;
                    }
                    self.check = 1;
                    p.adler = Some(1);
                    self.mode = Type;
                }
                _ => break,
            }
        }
        p
    }

    /// Decode until the next requested boundary, shortage, error or trailer.
    /// Only output[..written] is initialized. The caller updates checksums
    /// after the window allocation succeeds, except at a complete trailer.
    pub fn decode<const BACK: bool>(
        &mut self,
        input: &[u8],
        output: &mut [impl Slot],
        window: &[u8],
        flush: i32,
        mut p: Progress,
    ) -> Progress {
        use Mode::*;
        // A pull in the middle of a length code resumes that code before
        // rechecking the fast-path threshold, as in infback.c's PULLBYTE.
        let mut resume_code = BACK && self.mode == Len;
        loop {
            macro_rules! need {
                ($bits:expr) => {
                    if !self.need(input, &mut p.read, $bits) {
                        break;
                    }
                };
            }
            macro_rules! bad {
                ($msg:expr) => {{
                    p.message = Some($msg);
                    self.mode = Bad;
                    break;
                }};
            }
            match self.mode {
                Type if matches!(flush, 5 | 6) => break,
                // Preserve TYPE (and data_type bit 7) when a header ends
                // exactly at an input boundary. Only entry skips that stop.
                Type | TypeDo => {
                    if self.last != 0 {
                        self.take(self.bits & 7);
                        self.mode = Check;
                        continue;
                    }
                    need!(3);
                    self.last = self.take(1);
                    self.mode = match self.take(2) {
                        0 => Stored,
                        1 => {
                            self.lencode = FIXED_OFFSET;
                            self.lenbits = 9;
                            self.distcode = 512;
                            self.distbits = 5;
                            LenStart
                        }
                        2 => Table,
                        _ => bad!(c"invalid block type"),
                    };
                    if flush == 6 && self.mode == LenStart {
                        break;
                    }
                }
                Stored => {
                    self.take(self.bits & 7);
                    need!(32);
                    if self.hold & 65535 != (self.hold >> 16) ^ 65535 {
                        bad!(c"invalid stored block lengths");
                    }
                    self.length = self.hold as u32 & 65535;
                    self.clear_bits();
                    self.mode = CopyStart;
                    if flush == 6 {
                        break;
                    }
                }
                CopyStart => self.mode = Copy,
                Copy => {
                    if self.length == 0 {
                        self.mode = Type;
                        continue;
                    }
                    let n = (self.length as usize)
                        .min(input.len() - p.read)
                        .min(output.len() - p.written);
                    if n == 0 {
                        break;
                    }
                    write(
                        &mut output[p.written..p.written + n],
                        &input[p.read..p.read + n],
                    );
                    p.read += n;
                    p.written += n;
                    self.length -= n as u32;
                }
                Table => {
                    need!(14);
                    self.nlen = self.take(5) + 257;
                    self.ndist = self.take(5) + 1;
                    self.ncode = self.take(4) + 4;
                    if self.nlen > 286 || self.ndist > 30 {
                        bad!(c"too many length or distance symbols");
                    }
                    self.have = 0;
                    self.lens[..19].fill(0);
                    self.mode = LenLens;
                }
                LenLens => {
                    if self.have < self.ncode {
                        need!(3);
                        self.lens[ORDER[self.have as usize]] = self.take(3) as u16;
                        self.have += 1;
                        continue;
                    }
                    self.next = 0;
                    self.lencode = 0;
                    self.distcode = 0;
                    let Ok((width, n)) = tables::build(
                        Alphabet::Codes,
                        &self.lens[..19],
                        7,
                        &mut self.codes,
                        &mut self.work,
                    ) else {
                        bad!(c"invalid code lengths set");
                    };
                    self.lenbits = width;
                    self.next = n;
                    self.have = 0;
                    self.mode = CodeLens;
                }
                CodeLens => {
                    let total = self.nlen + self.ndist;
                    if self.have < total {
                        let Some(code) = self.peek(input, &mut p.read, 0, self.lenbits) else {
                            break;
                        };
                        let (extra, base) = match code.val {
                            16 => (2, 3),
                            17 => (3, 3),
                            18 => (7, 11),
                            _ => (0, 1),
                        };
                        need!(code.bits as u32 + extra);
                        self.take(code.bits as u32);
                        let value = match code.val {
                            16 if self.have == 0 => bad!(c"invalid bit length repeat"),
                            16 => self.lens[self.have as usize - 1],
                            17 | 18 => 0,
                            _ => code.val,
                        };
                        let end = self.have + base + self.take(extra);
                        if end > total {
                            bad!(c"invalid bit length repeat");
                        }
                        self.lens[self.have as usize..end as usize].fill(value);
                        self.have = end;
                        continue;
                    }
                    if self.lens[256] == 0 {
                        bad!(c"invalid code -- missing end-of-block");
                    }
                    self.next = 0;
                    let split = self.nlen as usize;
                    let Ok((width, n)) = tables::build(
                        Alphabet::Lens,
                        &self.lens[..split],
                        9,
                        &mut self.codes,
                        &mut self.work,
                    ) else {
                        bad!(c"invalid literal/lengths set");
                    };
                    self.next = n;
                    self.lenbits = width;
                    self.distcode = n;
                    let Ok((width, used)) = tables::build(
                        Alphabet::Dists,
                        &self.lens[split..total as usize],
                        6,
                        &mut self.codes[n..],
                        &mut self.work,
                    ) else {
                        bad!(c"invalid distances set");
                    };
                    self.next += used;
                    self.distbits = width;
                    self.mode = LenStart;
                    if flush == 6 {
                        break;
                    }
                }
                LenStart => self.mode = Len,
                Len => {
                    if !resume_code
                        && input.len() - p.read >= 6
                        && output.len() - p.written >= 258
                        && self.bits < 8
                    {
                        self.fast::<BACK>(input, output, window, &mut p);
                        continue;
                    }
                    resume_code = false;
                    self.back = 0;
                    let Some(code) = self.peek(input, &mut p.read, 0, self.lenbits) else {
                        break;
                    };
                    self.take(code.bits as u32);
                    self.back = code.bits as i32;
                    self.length = code.val as u32;
                    if code.op == 0 {
                        self.mode = Lit;
                    } else if code.op & 32 != 0 {
                        self.back = -1;
                        self.mode = Type;
                    } else if code.op & 64 != 0 {
                        bad!(c"invalid literal/length code");
                    } else {
                        self.extra = (code.op & 15) as u32;
                        self.mode = LenExt;
                    }
                }
                LenExt => {
                    need!(self.extra);
                    self.length += self.take(self.extra);
                    self.back += self.extra as i32;
                    self.was = self.length;
                    self.mode = Dist;
                }
                Dist => {
                    let Some(code) = self.peek(input, &mut p.read, self.distcode, self.distbits)
                    else {
                        break;
                    };
                    self.take(code.bits as u32);
                    self.back += code.bits as i32;
                    if code.op & 64 != 0 {
                        bad!(c"invalid distance code");
                    }
                    self.offset = code.val as u32;
                    self.extra = (code.op & 15) as u32;
                    self.mode = DistExt;
                }
                DistExt => {
                    need!(self.extra);
                    self.offset += self.take(self.extra);
                    self.back += self.extra as i32;
                    if BACK && self.offset as usize > p.written.max(self.whave as usize) {
                        bad!(c"invalid distance too far back");
                    }
                    self.mode = Match;
                }
                Match => {
                    let n = (self.length as usize).min(output.len() - p.written);
                    if n == 0 {
                        break;
                    }
                    if !copy_match::<BACK>(self, output, p.written, self.offset as usize, n, window)
                    {
                        bad!(c"invalid distance too far back");
                    }
                    p.written += n;
                    self.length -= n as u32;
                    if self.length == 0 {
                        self.mode = Len;
                    }
                }
                Lit => {
                    let Some(slot) = output.get_mut(p.written) else {
                        break;
                    };
                    slot.store(self.length as u8);
                    p.written += 1;
                    self.mode = Len;
                }
                Check => {
                    if self.wrap == 0 {
                        self.mode = Done;
                    } else {
                        self.need(input, &mut p.read, 32);
                    }
                    break;
                }
                _ => break,
            }
        }
        p
    }
}

#[inline(always)]
fn lookup(tree: &[Code], mask: usize, hold: &mut u64, consumed: &mut u32) -> Code {
    let mut code = tree[*hold as usize & mask];
    *hold >>= code.bits;
    *consumed += code.bits as u32;
    if code.op != 0 && code.op < 16 {
        code = tree[code.val as usize + (*hold as usize & ((1 << code.op) - 1))];
        *hold >>= code.bits;
        *consumed += code.bits as u32;
    }
    code
}

impl Inflate {
    // A full literal or match takes at most 15 + 5 + 15 + 13 bits and
    // writes at most 258 bytes. Only advance past bytes actually consumed.
    #[inline(never)]
    fn fast<const BACK: bool>(
        &mut self,
        input: &[u8],
        output: &mut [impl Slot],
        window: &[u8],
        p: &mut Progress,
    ) {
        let lens = self.tree();
        let dists = &lens[self.distcode..];
        let lmask = (1 << self.lenbits) - 1;
        let dmask = (1 << self.distbits) - 1;
        let mut pos = p.written;
        let mut at = p.read;
        let mut bits = self.bits;
        #[allow(clippy::unnecessary_cast)] // c_ulong can also be 32 bits.
        let mut hold = self.hold as u64;
        let mut mode = Mode::Len;
        while output.len() - pos >= 258 {
            if bits < 48 {
                if let Some(word) = input[at..].first_chunk::<8>() {
                    // Leave the partial high byte to be read again. Its
                    // already loaded low bits are identical on the refill.
                    hold |= u64::from_le_bytes(*word) << bits;
                    at += ((63 - bits) >> 3) as usize;
                    bits |= 56;
                } else {
                    if input.len() - at + (bits as usize >> 3) < 6 {
                        break;
                    }
                    while bits < 48 {
                        hold |= (input[at] as u64) << bits;
                        at += 1;
                        bits += 8;
                    }
                }
            }
            let mut consumed = 0;
            let code = lookup(lens, lmask, &mut hold, &mut consumed);
            if code.op == 0 {
                output[pos].store(code.val as u8);
                pos += 1;
            } else if code.op & 16 != 0 {
                let extra = code.op & 15;
                let len = code.val as usize + (hold as usize & ((1 << extra) - 1));
                hold >>= extra;
                consumed += extra as u32;
                let dist = lookup(dists, dmask, &mut hold, &mut consumed);
                if dist.op & 16 == 0 {
                    p.message = Some(c"invalid distance code");
                    mode = Mode::Bad;
                } else {
                    let extra = dist.op & 15;
                    let offset = dist.val as usize + (hold as usize & ((1 << extra) - 1));
                    hold >>= extra;
                    consumed += extra as u32;
                    if offset >= len && offset <= pos {
                        let from = pos - offset;
                        // Most matches are short and non-overlapping. Cover
                        // each end with a fixed-width copy without touching
                        // any bytes past the exact match.
                        macro_rules! pair {
                            ($n:expr) => {{
                                output.copy_within(from..from + $n, pos);
                                output.copy_within(from + len - $n..from + len, pos + len - $n);
                            }};
                        }
                        match len {
                            3 => pair!(2),
                            4..=7 => pair!(4),
                            8..=15 => pair!(8),
                            16..=32 => pair!(16),
                            _ => output.copy_within(from..from + len, pos),
                        }
                        pos += len;
                    } else if !copy_match::<BACK>(self, output, pos, offset, len, window) {
                        p.message = Some(c"invalid distance too far back");
                        mode = Mode::Bad;
                    } else {
                        pos += len;
                    }
                }
            } else if code.op & 32 != 0 {
                mode = Mode::Type;
            } else {
                p.message = Some(c"invalid literal/length code");
                mode = Mode::Bad;
            }
            bits -= consumed;
            if mode != Mode::Len {
                break;
            }
        }
        at -= (bits >> 3) as usize;
        bits &= 7;
        hold &= (1 << bits) - 1;
        if BACK {
            p.fast_exit = Some((at, pos));
        }
        p.read = at;
        p.written = pos;
        self.bits = bits;
        self.hold = hold as c_ulong;
        self.mode = mode;
        if mode == Mode::Type {
            self.back = -1;
        }
    }
}

/// Extra fields count down, while name and comment count up. Intersect
/// the current field chunk with the capacity registered by the caller.
pub fn field_range(mode: Mode, n: u32, total: u32, max: u32, len: usize) -> Option<(usize, usize)> {
    let index = if mode == Mode::Extra {
        total.wrapping_sub(n)
    } else {
        n
    };
    if index >= max {
        return None;
    }
    Some((index as usize, len.min((max - index) as usize)))
}
