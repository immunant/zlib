//! Adler-32, adapted from Mark Adler's adler32.c. See the root LICENSE.

const BASE: u32 = 65521;
// At most 128 rows of 16 bytes. Two column sums fit in a u16
// (2 * 128 * 255 = 65,280). Even starting at 65,535, the second
// Adler sum stays below 2^32 before reduction.
const NMAX: usize = 2048;

#[inline]
fn subtract_once(value: u32, base: u32) -> u32 {
    if value >= base { value - base } else { value }
}

pub fn update(seed: u32, data: &[u8]) -> u32 {
    let mut a = seed & 0xffff;
    let mut b = seed >> 16;
    if let [byte] = data {
        // Match the single subtraction even for noncanonical initial sums.
        a = subtract_once(a + u32::from(*byte), BASE);
        b = subtract_once(b + a, BASE);
        return a | b << 16;
    }

    for chunk in data.chunks(NMAX) {
        let (rows, tail) = chunk.as_chunks::<16>();
        if !rows.is_empty() {
            // Keep independent sums per column so LLVM can vectorize the loop.
            // Every previous row contributes to all 16 prefixes of the next.
            // Pair its columns before widening since they have equal weight.
            // Keep individual columns for the final position-dependent sum.
            let mut columns = [0u16; 16];
            let mut previous = [0u32; 8];
            for row in rows {
                for i in 0..8 {
                    previous[i] += u32::from(columns[i] + columns[i + 8]);
                }
                for i in 0..16 {
                    columns[i] += u16::from(row[i]);
                }
            }
            b += rows.len() as u32 * 16 * a + 16 * previous.iter().sum::<u32>();
            for (i, &column) in columns.iter().enumerate() {
                b += (16 - i as u32) * u32::from(column);
                a += u32::from(column);
            }
        }
        for &byte in tail {
            a += u32::from(byte);
            b += a;
        }
        a %= BASE;
        b %= BASE;
    }
    // A non-null empty input also reduces both initial sums in zlib.
    if data.is_empty() {
        a %= BASE;
        b %= BASE;
    }
    a | b << 16
}

// Noncanonical seeds can leave 17 bits in the high sum after the C
// implementation's bounded reductions. Narrow only at the ABI boundary.
pub fn combine(first: u32, second: u32, len: i64) -> u64 {
    if len < 0 {
        return u32::MAX.into();
    }
    let n = (len % i64::from(BASE)) as u32;
    let a = (first & 0xffff) + (second & 0xffff) + BASE - 1;
    let b = n * (first & 0xffff) % BASE + (first >> 16) + (second >> 16) + BASE - n;
    // Preserve the reference's bounded reductions for arbitrary inputs.
    let low = subtract_once(subtract_once(a, BASE), BASE);
    let high = subtract_once(subtract_once(b, 2 * BASE), BASE);
    u64::from(low) | (u64::from(high) << 16)
}

#[cfg(test)]
mod tests;
