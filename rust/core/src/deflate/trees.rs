//! DEFLATE Huffman coding, adapted from trees.c. Frequencies become
//! reversed canonical codes in place once the length distribution is known.
use super::{Encoder, Node};

const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];
const REPEAT_BITS: [u16; 19] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3, 7];

const fn fixed<const N: usize>() -> [Node; N] {
    let mut nodes = [Node { value: 0, link: 0 }; N];
    let mut n = 0;
    while n < N {
        let (code, len) = if N == 30 {
            (n, 5)
        } else {
            match n {
                0..=143 => (48 + n, 8),
                144..=255 => (400 + n - 144, 9),
                256..=279 => (n - 256, 7),
                _ => (192 + n - 280, 8),
            }
        };
        nodes[n] = Node {
            value: (code as u16).reverse_bits() >> (16 - len),
            link: len,
        };
        n += 1;
    }
    nodes
}
static LITERAL: [Node; 286] = fixed();
static DISTANCE: [Node; 30] = fixed();

#[derive(Clone, Copy)]
struct Extra {
    symbol: u8,
    bits: u8,
    value: u16,
}

const fn extra(n: usize, group: usize) -> Extra {
    let bits = ((usize::BITS - n.leading_zeros()) as usize).saturating_sub(group + 1);
    let symbol = (bits << group) + (n >> bits);
    Extra {
        symbol: symbol as u8,
        bits: bits as u8,
        value: (n & ((1 << bits) - 1)) as u16,
    }
}

static LENGTH: [Extra; 256] = {
    let mut table = [extra(0, 2); 256];
    let mut i = 0;
    while i < 255 {
        table[i] = extra(i, 2);
        i += 1;
    }
    table[255] = Extra {
        symbol: 28,
        bits: 0,
        value: 0,
    };
    table
};

// Pack frequency, depth, and the ten-bit node index into each heap entry.
// Compare only the first two fields. Equal children select the right child.
const INDEX: u32 = 1023;
fn sink(heap: &mut [u32; 573], mut k: usize, end: usize, item: u32) {
    while 2 * k <= end {
        let mut child = 2 * k;
        if child < end && heap[child + 1] >> 10 <= heap[child] >> 10 {
            child += 1;
        }
        if item >> 10 <= heap[child] >> 10 {
            break;
        }
        heap[k] = heap[child];
        k = child;
    }
    heap[k] = item;
}

#[derive(Default)]
struct Cost {
    dynamic: u32,
    fixed: u32,
}

impl Cost {
    fn build(
        &mut self,
        heap: &mut [u32; 573],
        tree: &mut [Node],
        fixed: &[Node],
        elems: usize,
    ) -> usize {
        let limit = if elems == 19 { 7 } else { 15 };
        let mut size = 0;
        let mut count = 0;
        for (i, node) in tree[..elems].iter_mut().enumerate() {
            node.link = 0;
            if node.value != 0 {
                size += 1;
                count = i + 1;
                heap[size] = (u32::from(node.value) << 16) | i as u32;
            }
        }
        // Complete a degenerate alphabet with unused one-bit codes.
        while size < 2 {
            let i = if count <= 2 {
                count += 1;
                count - 1
            } else {
                0
            };
            size += 1;
            heap[size] = (1 << 16) | i as u32;
        }
        for k in (1..=size / 2).rev() {
            sink(heap, k, size, heap[k]);
        }
        let mut tail = heap.len();
        for parent in elems..elems + size - 1 {
            let a = heap[1];
            size -= 1;
            sink(heap, 1, size, heap[size + 1]);
            let b = heap[1];
            let left = a & INDEX;
            let right = b & INDEX;
            tail -= 2;
            heap[tail] = right;
            heap[tail + 1] = left;
            tree[left as usize].link = parent as u16;
            tree[right as usize].link = parent as u16;
            let frequency = (a & 0xffff0000) + (b & 0xffff0000);
            let depth = ((a & 0xfc00).max(b & 0xfc00)) + 1024;
            sink(heap, 1, size, frequency | depth | parent as u32);
        }
        tree[(heap[1] & INDEX) as usize].link = 0;
        let mut lengths = [0u16; 16];
        let mut overflow = 0i32;
        for &i in &heap[tail..] {
            let n = i as usize;
            let mut bits = tree[tree[n].link as usize].link as usize + 1;
            if bits > limit {
                bits = limit;
                overflow += 1;
            }
            tree[n].link = bits as u16;
            if n < elems {
                lengths[bits] += 1;
            }
        }
        if overflow > 0 {
            // Split a shorter leaf and remove a pair at the limit. Assign
            // the longest corrected lengths to least frequent leaves first.
            while overflow > 0 {
                let mut bits = limit - 1;
                while lengths[bits] == 0 {
                    bits -= 1;
                }
                lengths[bits] -= 1;
                lengths[bits + 1] += 2;
                lengths[limit] -= 1;
                overflow -= 2;
            }
            let mut h = heap.len();
            for bits in (1..=limit).rev() {
                for _ in 0..lengths[bits] {
                    h -= 1;
                    while heap[h] as usize >= elems {
                        h -= 1;
                    }
                    tree[heap[h] as usize].link = bits as u16;
                }
            }
        }
        let mut code = 0u16;
        for len in &mut lengths[1..] {
            code <<= 1;
            let start = code;
            code += *len;
            *len = start;
        }
        for (i, node) in tree[..count].iter_mut().enumerate() {
            let bits = node.link;
            if bits == 0 {
                continue;
            }
            let extra = match elems {
                19 => REPEAT_BITS[i],
                30 => (i / 2).saturating_sub(1) as u16,
                _ if (265..285).contains(&i) => ((i - 261) / 4) as u16,
                _ => 0,
            };
            let freq = u32::from(node.value);
            self.dynamic += freq * u32::from(bits + extra);
            if !fixed.is_empty() {
                self.fixed += freq * u32::from(fixed[i].link + extra);
            }
            let next = &mut lengths[bits as usize];
            node.value = next.reverse_bits() >> (16 - bits);
            *next += 1;
        }
        count
    }
}

// Walk the same runs when counting frequencies and writing the header.
fn runs(mut nodes: &[Node], mut emit: impl FnMut(usize, u16)) {
    let mut prev = 16;
    while let Some(node) = nodes.first() {
        let len = node.link as usize;
        let max = if len == 0 {
            138
        } else if len == prev {
            6
        } else {
            7
        };
        let mut count = 1;
        while count < max && count < nodes.len() && nodes[count].link == node.link {
            count += 1;
        }
        nodes = &nodes[count..];
        if len == 0 && count >= 3 {
            if count <= 10 {
                emit(17, count as u16 - 3);
            } else {
                emit(18, count as u16 - 11);
            }
        } else {
            if len != prev {
                emit(len, 0);
                count -= 1;
            }
            if count >= 3 {
                emit(16, count as u16 - 3);
            } else {
                for _ in 0..count {
                    emit(len, 0);
                }
            }
        }
        prev = len;
    }
}

struct Writer<'a> {
    buf: &'a mut [u8],
    pos: usize,
    bits: u64,
    valid: u32,
}

impl<'a> Writer<'a> {
    fn new(e: &Encoder, buf: &'a mut [u8], pos: usize) -> Self {
        Self {
            buf,
            pos,
            bits: e.bi_buf.into(),
            valid: e.bi_valid as u32,
        }
    }

    #[inline]
    fn put(&mut self, value: u16, width: u16) {
        self.bits |= u64::from(value) << self.valid;
        self.valid += u32::from(width);
        if self.valid > 32 {
            self.buf[self.pos..self.pos + 4].copy_from_slice(&(self.bits as u32).to_le_bytes());
            self.pos += 4;
            self.bits >>= 32;
            self.valid -= 32;
        }
    }

    #[inline]
    fn code(&mut self, node: Node) {
        self.put(node.value, node.link);
    }

    fn save(mut self, e: &mut Encoder, flush: bool) -> usize {
        // send_bits leaves up to 16 bits buffered even at a word boundary.
        let bytes = if flush {
            self.valid / 8
        } else if self.valid > 16 {
            2
        } else {
            0
        };
        let end = self.pos + bytes as usize;
        self.buf[self.pos..end].copy_from_slice(&self.bits.to_le_bytes()[..bytes as usize]);
        self.bits >>= bytes * 8;
        e.bi_buf = self.bits as u16;
        e.bi_valid = (self.valid - bytes * 8) as i32;
        end
    }

    fn windup(mut self, e: &mut Encoder) -> usize {
        e.bi_used = ((self.valid as i32 - 1) & 7) + 1;
        self.valid = self.valid.next_multiple_of(8);
        self.save(e, true)
    }

    fn symbols(&mut self, e: &Encoder, literals: &[Node], distances: &[Node]) {
        let mut i = e.sym_offset;
        let end = i + e.sym_next as usize;
        while i < end {
            let token = &self.buf[i..i + 3];
            let dist = u16::from_le_bytes([token[0], token[1]]);
            let lc = token[2] as usize;
            i += 3;
            if dist == 0 {
                self.code(literals[lc]);
            } else {
                let l = LENGTH[lc];
                self.code(literals[257 + l.symbol as usize]);
                self.put(l.value, l.bits.into());
                let d = extra(dist as usize - 1, 1);
                self.code(distances[d.symbol as usize]);
                self.put(d.value, d.bits.into());
            }
        }
        self.code(literals[256]);
    }
}

impl Encoder {
    #[inline]
    pub fn tally(&mut self, buf: &mut [u8], dist: u16, lc: u8) -> bool {
        let i = self.sym_offset + self.sym_next as usize;
        let [lo, hi] = dist.to_le_bytes();
        buf[i..i + 3].copy_from_slice(&[lo, hi, lc]);
        self.sym_next += 3;
        if dist == 0 {
            self.literals[lc as usize].value += 1;
        } else {
            self.literals[257 + LENGTH[lc as usize].symbol as usize].value += 1;
            self.distances[extra(dist as usize - 1, 1).symbol as usize].value += 1;
        }
        self.sym_next == self.sym_end
    }

    fn detect_type(&self) -> i32 {
        for i in 0..32 {
            if 0xf3ffc07fu32 & (1 << i) != 0 && self.literals[i].value != 0 {
                return 0;
            }
        }
        i32::from(
            [9, 10, 13].iter().any(|&i| self.literals[i].value != 0)
                || self.literals[32..256].iter().any(|node| node.value != 0),
        )
    }

    /// Prime adds up to 16 low bits and immediately releases whole bytes.
    pub fn prime(&mut self, buf: &mut [u8; 2], bits: u16, value: u16) -> usize {
        let mut out = Writer::new(self, buf, 0);
        out.put(value & ((1u32 << bits) - 1) as u16, bits);
        out.save(self, true)
    }

    pub fn flush_bits(&mut self, buf: &mut [u8], pos: usize) -> usize {
        Writer::new(self, buf, pos).save(self, true)
    }

    pub fn align(&mut self, buf: &mut [u8], pos: usize) -> usize {
        let mut out = Writer::new(self, buf, pos);
        out.put(2, 10);
        out.save(self, true)
    }

    pub fn stored(&mut self, buf: &mut [u8], pos: usize, raw: &[u8], last: bool) -> usize {
        let mut out = Writer::new(self, buf, pos);
        out.put(last.into(), 3);
        let p = out.windup(self);
        let len = raw.len() as u16;
        buf[p..p + 2].copy_from_slice(&len.to_le_bytes());
        buf[p + 2..p + 4].copy_from_slice(&(!len).to_le_bytes());
        buf[p + 4..p + 4 + raw.len()].copy_from_slice(raw);
        p + 4 + raw.len()
    }

    pub fn flush_block(
        &mut self,
        buf: &mut [u8],
        pos: usize,
        raw: Option<&[u8]>,
        last: bool,
        data_type: &mut i32,
    ) -> usize {
        if self.level == 0 {
            self.init_block();
            let end = self.stored(buf, pos, raw.unwrap_or_default(), last);
            if last {
                self.bi_used = 8;
            }
            return end;
        }
        if *data_type == 2 {
            *data_type = self.detect_type();
        }
        let mut cost = Cost::default();
        let nl = cost.build(&mut self.heap, &mut self.literals, &LITERAL, 286);
        let nd = cost.build(&mut self.heap, &mut self.distances, &DISTANCE, 30);
        for tree in [&self.literals[..nl], &self.distances[..nd]] {
            runs(tree, |n, _| self.lengths[n].value += 1);
        }
        cost.build(&mut self.heap, &mut self.lengths, &[], 19);
        let mut nb = 19;
        while nb > 4 && self.lengths[ORDER[nb - 1]].link == 0 {
            nb -= 1;
        }
        let dynamic = (cost.dynamic + 14 + 3 * nb as u32 + 3).div_ceil(8);
        let fixed = (cost.fixed + 3).div_ceil(8);
        let use_fixed = self.strategy == 4 || fixed <= dynamic;
        let best = if use_fixed { fixed } else { dynamic };
        let end = if let Some(raw) = raw.filter(|data| data.len() + 4 <= best as usize) {
            self.stored(buf, pos, raw, last)
        } else {
            let mut out = Writer::new(self, buf, pos);
            if use_fixed {
                out.put(2 + last as u16, 3);
                out.symbols(self, &LITERAL, &DISTANCE);
            } else {
                out.put(4 + last as u16, 3);
                out.put(nl as u16 - 257, 5);
                out.put(nd as u16 - 1, 5);
                out.put(nb as u16 - 4, 4);
                for &n in &ORDER[..nb] {
                    out.put(self.lengths[n].link, 3);
                }
                for tree in [&self.literals[..nl], &self.distances[..nd]] {
                    runs(tree, |n, val| {
                        out.code(self.lengths[n]);
                        out.put(val, REPEAT_BITS[n]);
                    });
                }
                out.symbols(self, &self.literals, &self.distances);
            }
            out.save(self, false)
        };
        self.init_block();
        if last {
            Writer::new(self, buf, end).windup(self)
        } else {
            end
        }
    }
}
