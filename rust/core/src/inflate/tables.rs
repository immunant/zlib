//! DEFLATE decoding tables adapted from inftrees.c.
use super::Code;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Alphabet {
    Codes,
    Lens,
    Dists,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    Invalid,
    Space,
}

const INVALID: Code = Code {
    op: 64,
    bits: 1,
    val: 0,
};
const LENGTH: [u16; 31] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258, 0, 0,
];
const DISTANCE: [u16; 32] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577, 0, 0,
];

const fn entry(kind: Alphabet, symbol: u16, bits: u8) -> Code {
    let (op, val) = match kind {
        Alphabet::Dists => {
            let op = if symbol >= 30 {
                64
            } else {
                16 + symbol.saturating_sub(2) / 2
            };
            (op as u8, DISTANCE[symbol as usize])
        }
        Alphabet::Lens if symbol == 256 => (96, 0),
        Alphabet::Lens if symbol > 256 => {
            let index = symbol - 257;
            let op = match index {
                28 => 16,
                29 => 68,
                30 => 193,
                _ => 16 + index.saturating_sub(4) / 4,
            };
            (op as u8, LENGTH[index as usize])
        }
        _ => (0, symbol),
    };
    Code { op, bits, val }
}

// Values and operations are independent of the shape of the tree.
const fn entries<const N: usize>(kind: Alphabet) -> [Code; N] {
    let mut codes = [INVALID; N];
    let mut i = 0;
    while i < N {
        codes[i] = entry(kind, i as u16, 0);
        i += 1;
    }
    codes
}

static LENS: [Code; 288] = entries(Alphabet::Lens);
static DISTS: [Code; 32] = entries(Alphabet::Dists);

/// Build a root table and its subtables. Return actual root width and
/// total entries used. Links are offsets relative to the start of table.
pub fn build(
    kind: Alphabet,
    lens: &[u16],
    requested: u32,
    table: &mut [Code],
    work: &mut [u16; 288],
) -> Result<(u32, usize), Error> {
    let (entries, capacity): (&[Code], usize) = match kind {
        Alphabet::Codes => (&LENS[..19], 128),
        Alphabet::Lens => (&LENS, 852),
        Alphabet::Dists => (&DISTS, 592),
    };
    if lens.len() > entries.len() {
        return Err(Error::Invalid);
    }
    let limit = table.len().min(capacity);
    let mut count = [0usize; 16];
    for &len in lens {
        *count.get_mut(len as usize).ok_or(Error::Invalid)? += 1;
    }
    let Some(max) = (1..16).rfind(|&n| count[n] != 0) else {
        table.get_mut(..2).ok_or(Error::Space)?.fill(INVALID);
        return Ok((1, 2));
    };
    let min = (1..max).find(|&n| count[n] != 0).unwrap_or(max);
    let root = (requested as usize).clamp(min, max);
    let mut offsets = [0usize; 16];
    let mut left = 1usize << (min - 1);
    let mut total = 0;
    for len in min..=max {
        offsets[len] = total;
        total += count[len];
        left = (left << 1).checked_sub(count[len]).ok_or(Error::Invalid)?;
    }
    if left != 0 && (kind == Alphabet::Codes || max != 1) {
        return Err(Error::Invalid);
    }
    // Stable counting sort keeps symbols in canonical order within each length.
    for (sym, &len) in lens.iter().enumerate() {
        if len != 0 {
            let pos = &mut offsets[len as usize];
            work[*pos] = sym as u16;
            *pos += 1;
        }
    }
    let mut used = 1usize << root;
    if used > limit {
        return Err(Error::Space);
    }
    let mask = used - 1;
    let mut prefix = usize::MAX;
    let mut start = 0;
    let mut drop = 0;
    let mut huff = 0usize;
    let mut len = min;
    for &sym in &work[..total] {
        while count[len] == 0 {
            len += 1;
        }
        if len > root && huff & mask != prefix {
            prefix = huff & mask;
            start = used;
            drop = root;
            // Stop extending this subtable once its prefix is fully covered.
            let mut width = len - root;
            let mut free = 1usize << width;
            while root + width < max && free > count[root + width] {
                free = (free - count[root + width]) << 1;
                width += 1;
            }
            used += 1 << width;
            if used > limit {
                return Err(Error::Space);
            }
            table[prefix] = Code {
                op: width as u8,
                bits: root as u8,
                val: start as u16,
            };
        }
        let bits = len - drop;
        let code = Code {
            bits: bits as u8,
            ..entries[sym as usize]
        };
        let mut index = start + (huff >> drop);
        while index < used {
            table[index] = code;
            index += 1 << bits;
        }
        count[len] -= 1;
        // Increment in transmission order. Set the highest zero bit and
        // clear all more significant bits. The final successor is unused.
        let zeros = ((1usize << len) - 1) ^ huff;
        let bit = 1usize << (zeros | 1).ilog2();
        huff = (huff & (bit - 1)) | bit;
    }
    if left != 0 {
        table[1] = INVALID;
    }
    Ok((root as u32, used))
}

// Fixed codes use the canonical ranges in RFC 1951 section 3.2.6.
const fn fixed() -> [Code; 544] {
    let mut codes = [INVALID; 544];
    let mut i = 0;
    while i < 512 {
        let key = (i as u16).reverse_bits() >> 7;
        codes[i] = match key {
            0..=95 => entry(Alphabet::Lens, 256 + (key >> 2), 7),
            96..=383 => entry(Alphabet::Lens, (key >> 1) - 48, 8),
            384..=395 => entry(Alphabet::Lens, 280 + ((key - 384) >> 1), 8),
            396..=399 => Code { bits: 8, ..INVALID },
            _ => entry(Alphabet::Lens, 144 + key - 400, 9),
        };
        i += 1;
    }
    while i < 544 {
        codes[i] = entry(Alphabet::Dists, ((i - 512) as u16).reverse_bits() >> 11, 5);
        i += 1;
    }
    codes
}

pub static FIXED: [Code; 544] = fixed();

#[cfg(test)]
mod tests;
