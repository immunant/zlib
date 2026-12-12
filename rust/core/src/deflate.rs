//! Encoder state and size calculations adapted from deflate.h, deflate.c,
//! trees.c and compress.c. The C allocator observes the entire state size.
use core::ffi::{c_long, c_ulong};
pub mod encode;
pub mod history;
mod trees;

pub struct Config {
    pub wrap: i32,
    pub width: u32,
    pub hash_bits: u32,
    pub level: i32,
    pub strategy: i32,
}

impl Config {
    pub fn new(level: i32, method: i32, bits: i32, memory: i32, strategy: i32) -> Option<Self> {
        let level = if level == -1 { 6 } else { level };
        if method != 8
            || !(1..=9).contains(&memory)
            || !(0..=9).contains(&level)
            || !(0..=4).contains(&strategy)
        {
            return None;
        }
        let (wrap, width) = match bits {
            -15..=-9 => (0, -bits),
            8..=15 => (1, bits.max(9)),
            25..=31 => (2, bits - 16),
            _ => return None,
        };
        Some(Self {
            wrap,
            width: width as u32,
            hash_bits: memory as u32 + 7,
            level,
            strategy,
        })
    }
}

// The union fields in C change roles when frequencies are replaced by codes.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Node {
    pub value: u16,
    pub link: u16,
}

// Offsets in place of the two pointers in tree_desc keep state relocatable.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct TreeDesc {
    pub tree: usize,
    pub max_code: i32,
    pub fixed: usize,
}

#[repr(C)]
pub struct Encoder {
    pub ins_h: u32,
    pub hash_size: u32,
    pub hash_bits: u32,
    pub hash_mask: u32,
    pub hash_shift: u32,
    pub block_start: c_long,
    pub match_length: u32,
    pub prev_match: u32,
    pub match_available: i32,
    pub strstart: u32,
    pub match_start: u32,
    pub lookahead: u32,
    pub prev_length: u32,
    pub max_chain_length: u32,
    pub max_lazy_match: u32,
    pub level: i32,
    pub strategy: i32,
    pub good_match: u32,
    pub nice_match: i32,
    pub literals: [Node; 573],
    pub distances: [Node; 61],
    pub lengths: [Node; 39],
    pub descriptors: [TreeDesc; 3],
    pub bl_count: [u16; 16],
    pub heap: [u32; 573],
    pub heap_len: i32,
    pub heap_max: i32,
    pub depth: [u8; 573],
    pub sym_offset: usize,
    pub lit_bufsize: u32,
    pub sym_next: u32,
    pub sym_end: u32,
    pub opt_len: c_ulong,
    pub static_len: c_ulong,
    pub matches: u32,
    pub insert: u32,
    pub bi_buf: u16,
    pub bi_valid: i32,
    pub bi_used: i32,
    pub high_water: c_ulong,
    pub slid: i32,
}

const SETTINGS: [(u32, u32, i32, u32); 10] = [
    (0, 0, 0, 0),
    (4, 4, 8, 4),
    (4, 5, 16, 8),
    (4, 6, 32, 32),
    (4, 4, 16, 16),
    (8, 16, 32, 32),
    (8, 16, 128, 128),
    (8, 32, 128, 256),
    (32, 128, 258, 1024),
    (32, 258, 258, 4096),
];

impl Encoder {
    pub fn buffer_sizes(&self, width: u32) -> [(u32, u32); 4] {
        [
            (width, 2),
            (width, 2),
            (self.hash_size, 2),
            (self.lit_bufsize, 4),
        ]
    }

    pub fn configure(&mut self, c: &Config) {
        self.hash_bits = c.hash_bits;
        self.hash_size = 1 << c.hash_bits;
        self.hash_mask = self.hash_size - 1;
        self.hash_shift = c.hash_bits.div_ceil(3);
        self.lit_bufsize = self.hash_size / 2;
        self.sym_offset = self.lit_bufsize as usize;
        self.sym_end = (self.lit_bufsize - 1) * 3;
        self.level = c.level;
        self.strategy = c.strategy;
    }

    pub fn init_block(&mut self) {
        self.literals[..286].fill(Node::default());
        self.distances[..30].fill(Node::default());
        self.lengths[..19].fill(Node::default());
        self.literals[256].value = 1;
        self.opt_len = 0;
        self.static_len = 0;
        self.sym_next = 0;
        self.matches = 0;
    }

    pub fn set_level(&mut self, level: i32) {
        self.level = level;
        (
            self.good_match,
            self.max_lazy_match,
            self.nice_match,
            self.max_chain_length,
        ) = SETTINGS[self.level as usize];
    }

    pub fn changes_algorithm(&self, level: i32, strategy: i32) -> bool {
        let mode = |n| match n {
            0 => 0,
            1..=3 => 1,
            _ => 2,
        };
        self.strategy != strategy || mode(level) != mode(self.level)
    }

    pub fn reset(&mut self, keep: bool) {
        self.bi_buf = 0;
        self.bi_valid = 0;
        self.bi_used = 0;
        self.init_block();
        if !keep {
            self.slid = 0;
            self.set_level(self.level);
            self.strstart = 0;
            self.block_start = 0;
            self.lookahead = 0;
            self.insert = 0;
            self.match_length = 2;
            self.prev_length = 2;
            self.match_available = 0;
            self.ins_h = 0;
        }
    }
}

/// Default compression uses blocks of up to 16383 symbols.
pub fn tight_bound(len: usize, wrapper: usize) -> usize {
    len.saturating_add((len >> 12) + (len >> 14) + (len >> 25) + 7)
        .saturating_add(wrapper)
}

pub fn bound(len: usize, settings: Option<(u32, u32, i32)>, wrapper: usize) -> usize {
    let fixed = len.saturating_add((len >> 3) + (len >> 8) + (len >> 9) + 4);
    let stored = len.saturating_add((len >> 5) + (len >> 7) + (len >> 11) + 7);
    match settings {
        None => fixed.max(stored).saturating_add(18),
        Some((15, 15, _)) => tight_bound(len, wrapper),
        Some((width, hash, level)) if width <= hash && level != 0 => fixed.saturating_add(wrapper),
        Some(_) => stored.saturating_add(wrapper),
    }
}

#[cfg(test)]
mod tests;

pub mod driver;
