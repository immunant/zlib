//! Sliding window and hash chains shared by dictionary loading and deflate.
use super::Encoder;

pub const MIN_LOOKAHEAD: usize = 262;

/// Window and previous-position slices cover the initialized prefixes of
/// the allocated arrays. Width is the logical size of a single window.
pub struct History<'a> {
    pub width: usize,
    pub window: &'a mut [u8],
    pub prev: &'a mut [u16],
    pub head: &'a mut [u16],
}

impl History<'_> {
    pub fn slide_hash(&mut self) {
        let width = self.width as u16;
        for entry in self.head.iter_mut() {
            *entry = entry.saturating_sub(width);
        }
        for entry in self.prev.iter_mut() {
            *entry = entry.saturating_sub(width);
        }
    }
}

impl Encoder {
    #[inline]
    pub fn insert_string(&mut self, h: &mut History<'_>, pos: usize) -> u16 {
        self.ins_h =
            ((self.ins_h << self.hash_shift) ^ u32::from(h.window[pos + 2])) & self.hash_mask;
        let head = &mut h.head[self.ins_h as usize];
        let previous = *head;
        h.prev[pos & (h.width - 1)] = previous;
        *head = pos as u16;
        previous
    }

    /// Fill until a match search has enough lookahead or input runs out.
    /// The caller supplies room for the new input up to twice the width.
    pub fn fill_window(&mut self, h: &mut History<'_>, input: &[u8]) -> usize {
        let mut read = 0;
        loop {
            let mut end = (self.strstart + self.lookahead) as usize;
            if self.strstart as usize >= 2 * h.width - MIN_LOOKAHEAD {
                h.window.copy_within(h.width..end, 0);
                end -= h.width;
                self.match_start = self.match_start.wrapping_sub(h.width as u32);
                self.strstart -= h.width as u32;
                self.block_start -= h.width as core::ffi::c_long;
                self.insert = self.insert.min(self.strstart);
                h.slide_hash();
                self.slid = 1;
            }
            if read == input.len() {
                break;
            }
            let n = (2 * h.width - end).min(input.len() - read);
            h.window[end..end + n].copy_from_slice(&input[read..read + n]);
            read += n;
            self.lookahead += n as u32;
            if self.lookahead + self.insert >= 3 {
                let mut pos = (self.strstart - self.insert) as usize;
                self.ins_h = ((u32::from(h.window[pos]) << self.hash_shift)
                    ^ u32::from(h.window[pos + 1]))
                    & self.hash_mask;
                while self.insert != 0 && self.lookahead + self.insert >= 3 {
                    self.insert_string(h, pos);
                    self.insert -= 1;
                    pos += 1;
                }
            }
            if self.lookahead as usize >= MIN_LOOKAHEAD || read == input.len() {
                break;
            }
        }
        read
    }

    /// The wrapper checksum covers the original dictionary. Only its suffix
    /// of at most one window arrives here.
    pub fn dictionary(&mut self, h: &mut History<'_>, data: &[u8], raw: bool) {
        if raw && data.len() == h.width {
            h.head.fill(0);
            self.slid = 0;
            self.strstart = 0;
            self.block_start = 0;
            self.insert = 0;
        }
        let mut read = self.fill_window(h, data);
        while self.lookahead >= 3 {
            let end = (self.strstart + self.lookahead - 2) as usize;
            for pos in self.strstart as usize..end {
                self.insert_string(h, pos);
            }
            self.strstart = end as u32;
            self.lookahead = 2;
            read += self.fill_window(h, &data[read..]);
        }
        self.strstart += self.lookahead;
        self.block_start = self.strstart as core::ffi::c_long;
        self.insert = self.lookahead;
        self.lookahead = 0;
        self.match_length = 2;
        self.prev_length = 2;
        self.match_available = 0;
    }
}
