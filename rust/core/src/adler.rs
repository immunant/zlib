//! Adler-32, adapted from Mark Adler's adler32.c. See the root LICENSE.

const BASE: u32 = 65521;
// Even with two initial 16-bit sums of 65535, the largest possible
// second sum after this many bytes is 4,294,773,495, which fits u32.
const NMAX: usize = 5552;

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
            let mut columns = [0u32; 16];
            let mut previous = [0u32; 16];
            for row in rows {
                for i in 0..16 {
                    previous[i] += columns[i];
                    columns[i] += u32::from(row[i]);
                }
            }
            b += rows.len() as u32 * 16 * a;
            for i in 0..16 {
                b += 16 * previous[i] + (16 - i as u32) * columns[i];
                a += columns[i];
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
mod tests {
    use super::*;

    #[test]
    fn vectors_and_split_points() {
        let bytes = b"Wikipedia";
        assert_eq!(update(1, bytes), 0x11e60398);
        for i in 0..=bytes.len() {
            let (left, right) = bytes.split_at(i);
            assert_eq!(
                combine(update(1, left), update(1, right), right.len() as i64),
                u64::from(update(1, bytes))
            );
        }
        assert_eq!(combine(1, 1, -1), u64::from(u32::MAX));
        assert_eq!(update(u32::MAX, &[]), 0x000e000e);
    }

    #[test]
    fn noncanonical_combination_retains_bit_32() {
        assert_eq!(combine(0xfffffff0, 0xfffffff0, 1), 0x1_000b_ffee);
    }

    #[test]
    fn block_boundaries() {
        let bytes = [255; NMAX * 2 + 17];
        for n in [15, 16, 17, NMAX - 1, NMAX, NMAX + 1, bytes.len()] {
            let mut a = 65535u64;
            let mut b = a;
            for _ in 0..n {
                a += 255;
                b += a;
            }
            assert_eq!(
                update(u32::MAX, &bytes[..n]),
                ((a % 65521) | ((b % 65521) << 16)) as u32
            );
        }
    }
}
