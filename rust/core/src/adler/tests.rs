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
    let bytes = [255; NMAX * 3 + 17];
    for n in [
        15,
        16,
        17,
        NMAX - 1,
        NMAX,
        NMAX + 1,
        5551,
        5552,
        5553,
        bytes.len(),
    ] {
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

#[test]
fn paired_columns_keep_distinct_weights() {
    let mut data = [0; NMAX * 2 + 16];
    for (i, byte) in data.iter_mut().enumerate() {
        *byte = (i * 37 + i / 16) as u8;
    }
    for n in [16, 31, NMAX - 1, NMAX, NMAX + 1, data.len()] {
        let (mut a, mut b) = (1u32, 0u32);
        for &byte in &data[..n] {
            a = (a + u32::from(byte)) % BASE;
            b = (b + a) % BASE;
        }
        assert_eq!(update(1, &data[..n]), a | (b << 16));
    }
}
