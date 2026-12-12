//! Reflected CRC-32 with independent word chains, adapted from crc32.c
//! by Mark Adler. See the root LICENSE.

const POLYNOMIAL: u32 = 0xedb88320;
const ONE: u32 = 1 << 31;
const LANES: usize = 5;
const STRIDE: usize = LANES * 4;

const fn shift(value: u32) -> u32 {
    (value >> 1) ^ if value & 1 != 0 { POLYNOMIAL } else { 0 }
}

const fn byte_table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = i as u32;
        let mut bit = 0;
        while bit < 8 {
            value = shift(value);
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
}

pub static TABLE: [u32; 256] = byte_table();

const fn extend(crc: u32, byte: u8) -> u32 {
    (crc >> 8) ^ TABLE[(crc as u8 ^ byte) as usize]
}

// Each byte's table entry includes the zero-byte shifts up to the next
// word of the same lane. Other lanes are folded in at the last block.
const fn word_tables() -> [[u32; 256]; 4] {
    let mut tables = [[0; 256]; 4];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut pos = STRIDE;
        while pos > 0 {
            pos -= 1;
            crc = extend(crc, 0);
            if pos < 4 {
                tables[pos][i] = crc;
            }
        }
        i += 1;
    }
    tables
}

static WORD: [[u32; 256]; 4] = word_tables();

#[inline]
fn advance(word: u32) -> u32 {
    let bytes = word.to_le_bytes();
    let mut next = 0;
    for i in 0..4 {
        next ^= WORD[i][bytes[i] as usize];
    }
    next
}

pub fn update(seed: u32, data: &[u8]) -> u32 {
    let mut crc = !seed;
    let (blocks, tail) = data.as_chunks::<STRIDE>();
    if let Some((last, preceding)) = blocks.split_last() {
        let mut lanes = [0; LANES];
        lanes[0] = crc;
        for block in preceding {
            let (words, _) = block.as_chunks::<4>();
            for i in 0..LANES {
                lanes[i] = advance(u32::from_le_bytes(words[i]) ^ lanes[i]);
            }
        }
        crc = 0;
        for (lane, word) in lanes.into_iter().zip(last.as_chunks::<4>().0) {
            crc ^= lane;
            for &byte in word {
                crc = extend(crc, byte);
            }
        }
    }
    for &byte in tail {
        crc = extend(crc, byte);
    }
    !crc
}

// In reflected representation, bit 31 is the constant coefficient.
const fn multiply(mut a: u32, mut b: u32) -> u32 {
    let mut product = 0;
    while a != 0 {
        if a & ONE != 0 {
            product ^= b;
        }
        a <<= 1;
        b = shift(b);
    }
    product
}

const fn powers() -> [u32; 32] {
    let mut table = [0; 32];
    table[0] = extend(ONE, 0);
    let mut i = 1;
    while i < table.len() {
        table[i] = multiply(table[i - 1], table[i - 1]);
        i += 1;
    }
    table
}

const POWERS: [u32; 32] = powers();

pub fn operator(len: i64) -> u32 {
    if len < 0 {
        return 0;
    }
    let mut n = len as u64;
    let mut op = ONE;
    while n != 0 {
        let bit = n.trailing_zeros() as usize;
        op = multiply(POWERS[bit % 32], op);
        n &= n - 1;
    }
    op
}

pub fn combine(first: u32, second: u32, op: u32) -> u32 {
    if op == 0 {
        0
    } else {
        multiply(op, first) ^ second
    }
}

#[cfg(test)]
mod tests;
