//! Block formation and hash-chain search adapted from deflate.c.
use super::{
    Encoder,
    history::{History, MIN_LOOKAHEAD},
};
use core::ffi::c_long;

#[derive(PartialEq, Eq)]
pub enum Step {
    Input,
    Full,
    Done,
    Last,
}

#[inline]
fn common(a: &[u8; 258], b: &[u8; 258]) -> usize {
    // The first two bytes already match. Check eight more at a time,
    // with the earliest mismatch in the low bits on either byte order.
    let mut i = 2;
    while i < 258 {
        let diff = u64::from_le_bytes(a[i..i + 8].try_into().unwrap())
            ^ u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        if diff != 0 {
            return i + diff.trailing_zeros() as usize / 8;
        }
        i += 8;
    }
    258
}

impl Encoder {
    #[inline]
    fn longest(&mut self, h: &History<'_>, mut candidate: usize) -> u32 {
        let pos = self.strstart as usize;
        let limit = pos.saturating_sub(h.width - MIN_LOOKAHEAD);
        let nice = (self.nice_match as u32).min(self.lookahead).min(258) as usize;
        let mut chain = self.max_chain_length;
        if self.prev_length >= self.good_match {
            chain >>= 2;
        }
        let mut best = self.prev_length as usize;
        if best >= 258 {
            return 258.min(self.lookahead);
        }
        // Include the preceding byte in both views. When switching from
        // fast to lazy search the inherited length can be zero. The
        // two-byte tail comparison then starts one byte before the match.
        let scan: &[u8; 259] = h.window[pos - 1..pos + 258].try_into().unwrap();
        let mut tail: [u8; 2] = scan[best..best + 2].try_into().unwrap();
        loop {
            let m: &[u8; 259] = h.window[candidate - 1..candidate + 258].try_into().unwrap();
            if m[best..best + 2] == tail && m[1..3] == scan[1..3] {
                let len = common(scan[1..].try_into().unwrap(), m[1..].try_into().unwrap());
                if len > best {
                    self.match_start = candidate as u32;
                    best = len;
                    if len >= nice {
                        break;
                    }
                    tail = scan[best..best + 2].try_into().unwrap();
                }
            }
            let next = h.prev[candidate & (h.width - 1)] as usize;
            chain = chain.wrapping_sub(1);
            if next <= limit || chain == 0 || next >= candidate {
                break;
            }
            candidate = next;
        }
        (best as u32).min(self.lookahead)
    }

    #[inline]
    fn fast(&mut self, h: &mut History<'_>, buf: &mut [u8]) -> bool {
        let pos = self.strstart as usize;
        let head = if self.lookahead >= 3 {
            self.insert_string(h, pos) as usize
        } else {
            0
        };
        let len = if head != 0 && pos.wrapping_sub(head) <= h.width - MIN_LOOKAHEAD {
            self.match_length = self.longest(h, head);
            self.match_length
        } else {
            2
        };
        if len < 3 {
            self.strstart += 1;
            self.lookahead -= 1;
            return self.tally(buf, 0, h.window[pos]);
        }
        let full = self.tally(
            buf,
            (self.strstart - self.match_start) as u16,
            (len - 3) as u8,
        );
        self.lookahead -= len;
        self.strstart += len;
        let end = self.strstart as usize;
        if len <= self.max_lazy_match && self.lookahead >= 3 {
            for i in pos + 1..end {
                self.insert_string(h, i);
            }
        } else if self.lookahead >= 2 {
            self.ins_h = ((u32::from(h.window[end]) << self.hash_shift)
                ^ u32::from(h.window[end + 1]))
                & self.hash_mask;
        }
        self.match_length = 0;
        full
    }

    #[inline]
    fn lazy(&mut self, h: &mut History<'_>, buf: &mut [u8]) -> bool {
        let pos = self.strstart as usize;
        let head = if self.lookahead >= 3 {
            self.insert_string(h, pos) as usize
        } else {
            0
        };
        let prev = self.match_length;
        let old = self.match_start;
        self.prev_length = prev;
        self.match_length = 2;
        if head != 0
            && prev < self.max_lazy_match
            && pos.wrapping_sub(head) <= h.width - MIN_LOOKAHEAD
        {
            let len = self.longest(h, head);
            if !(len <= 5
                && (self.strategy == 1
                    || (len == 3 && self.strstart.wrapping_sub(self.match_start) > 4096)))
            {
                self.match_length = len;
            }
        }
        if prev >= 3 && self.match_length <= prev {
            let full = self.tally(buf, (self.strstart - 1 - old) as u16, (prev - 3) as u8);
            let end = (self.strstart + self.lookahead - 2) as usize;
            self.lookahead -= prev - 1;
            self.strstart += prev - 1;
            for i in pos + 1..end.min(self.strstart as usize) {
                self.insert_string(h, i);
            }
            self.match_available = 0;
            self.match_length = 2;
            self.prev_length = 0;
            full
        } else {
            let full = self.match_available != 0 && self.tally(buf, 0, h.window[pos - 1]);
            self.match_available = 1;
            self.strstart += 1;
            self.lookahead -= 1;
            full
        }
    }

    pub fn encode(
        &mut self,
        h: &mut History<'_>,
        buf: &mut [u8],
        input: &[u8],
        flush: i32,
    ) -> (usize, Step) {
        match self.strategy {
            2 => self.tokens::<2>(h, buf, input, flush),
            3 => self.tokens::<3>(h, buf, input, flush),
            _ if self.level <= 3 => self.tokens::<0>(h, buf, input, flush),
            _ => self.tokens::<1>(h, buf, input, flush),
        }
    }

    fn tokens<const MODE: u8>(
        &mut self,
        h: &mut History<'_>,
        buf: &mut [u8],
        input: &[u8],
        flush: i32,
    ) -> (usize, Step) {
        let min = match MODE {
            2 => 1,
            3 => 259,
            _ => 262,
        };
        let mut read = 0;
        loop {
            if self.lookahead < min {
                read += self.fill_window(h, &input[read..]);
                if self.lookahead < min && flush == 0 {
                    return (read, Step::Input);
                }
                if self.lookahead == 0 {
                    break;
                }
            }
            let full = match MODE {
                0 => self.fast(h, buf),
                1 => self.lazy(h, buf),
                _ => {
                    let pos = self.strstart as usize;
                    let mut len = 0;
                    if MODE == 3 && pos > 0 && self.lookahead >= 3 {
                        let b = h.window[pos - 1];
                        if h.window[pos..pos + 2] == [b, b] {
                            len = common(
                                h.window[pos..pos + 258].try_into().unwrap(),
                                h.window[pos - 1..pos + 257].try_into().unwrap(),
                            ) as u32;
                            len = len.min(self.lookahead);
                        }
                    }
                    self.match_length = 0;
                    if len >= 3 {
                        self.lookahead -= len;
                        self.strstart += len;
                        self.tally(buf, 1, (len - 3) as u8)
                    } else {
                        self.lookahead -= 1;
                        self.strstart += 1;
                        self.tally(buf, 0, h.window[pos])
                    }
                }
            };
            if full {
                return (read, Step::Full);
            }
        }
        if MODE == 1 && self.match_available != 0 {
            self.tally(buf, 0, h.window[self.strstart as usize - 1]);
            self.match_available = 0;
        }
        self.insert = if MODE < 2 { self.strstart.min(2) } else { 0 };
        (read, if flush == 4 { Step::Last } else { Step::Done })
    }

    pub fn emit(&mut self, h: &History<'_>, buf: &mut [u8], last: bool, kind: &mut i32) -> usize {
        // A lazy search may still be holding the next block's first byte.
        let end = self.strstart as usize - self.match_available as usize;
        let raw = (self.block_start >= 0).then(|| &h.window[self.block_start as usize..end]);
        self.block_start = end as c_long;
        self.flush_block(buf, 0, raw, last, kind)
    }
}

impl Encoder {
    /// Reserve a level-zero block that fits directly in caller output.
    pub fn direct(
        &mut self,
        h: &History<'_>,
        buf: &mut [u8],
        avail: u32,
        room: u32,
        flush: i32,
    ) -> Option<(usize, usize, usize, bool)> {
        let header = (self.bi_valid as usize + 42) >> 3;
        let space = (room as usize).checked_sub(header)?;
        let left = self.strstart as usize - self.block_start as usize;
        let total = left.saturating_add(avail as usize);
        let len = space.min(65535).min(total);
        if len < (self.lit_bufsize as usize * 4 - 5).min(h.width)
            && (flush == 0 || (len == 0 && flush != 4) || len != total)
        {
            return None;
        }
        let last = flush == 4 && len == total;
        let n = self.stored(buf, 0, &[], last);
        buf[n - 4..n - 2].copy_from_slice(&(len as u16).to_le_bytes());
        buf[n - 2..n].copy_from_slice(&(!(len as u16)).to_le_bytes());
        Some((n, len.min(left), len.saturating_sub(left), last))
    }

    fn slide_stored(&mut self, h: &mut History<'_>) {
        h.window.copy_within(h.width..self.strstart as usize, 0);
        self.strstart -= h.width as u32;
        self.insert = self.insert.min(self.strstart);
        self.matches = (self.matches + 1).min(2);
    }

    /// Retain the directly copied suffix in case the level later changes.
    pub fn remember(&mut self, h: &mut History<'_>, suffix: &[u8]) {
        if suffix.len() == h.width {
            self.matches = 2;
            self.strstart = 0;
            self.insert = 0;
        } else if self.strstart as usize + suffix.len() >= 2 * h.width {
            self.slide_stored(h);
        }
        self.append(h, suffix);
        self.block_start = self.strstart as c_long;
    }

    fn append(&mut self, h: &mut History<'_>, data: &[u8]) {
        let start = self.strstart as usize;
        h.window[start..start + data.len()].copy_from_slice(data);
        self.strstart += data.len() as u32;
        self.insert = (self.insert + data.len() as u32).min(h.width as u32);
    }

    pub fn buffered(
        &mut self,
        h: &mut History<'_>,
        buf: &mut [u8],
        input: &[u8],
        flush: i32,
    ) -> (usize, usize, bool) {
        if self.strstart as usize + input.len() > 2 * h.width
            && self.block_start >= h.width as c_long
        {
            self.block_start -= h.width as c_long;
            self.slide_stored(h);
        }
        let read = input.len().min(2 * h.width - self.strstart as usize);
        self.append(h, &input[..read]);
        let room =
            (self.lit_bufsize as usize * 4 - ((self.bi_valid as usize + 42) >> 3)).min(65535);
        let start = self.block_start as usize;
        let left = self.strstart as usize - start;
        if left >= room.min(h.width)
            || ((left > 0 || flush == 4) && flush != 0 && read == input.len() && left <= room)
        {
            let n = left.min(room);
            let last = flush == 4 && read == input.len() && n == left;
            self.block_start += n as c_long;
            let pending = self.stored(buf, 0, &h.window[start..start + n], last);
            (read, pending, last)
        } else {
            (read, 0, false)
        }
    }
}
