use super::*;

#[test]
fn known_answers() {
    assert_eq!(update(0, b"123456789"), 0xcbf43926);
    assert_eq!(operator(-1), 0);
    assert_eq!(operator(0), ONE);
    assert_eq!(combine(42, 17, 0), 0);
    assert_eq!(combine(42, 17, ONE), 42 ^ 17);
}

#[test]
fn compare_all_tails_and_splits() {
    let mut buf = [0; STRIDE * 6];
    for (i, byte) in buf.iter_mut().enumerate() {
        *byte = (i * 139) as u8;
    }
    for i in 0..=buf.len() {
        let (a, b) = buf.split_at(i);
        let seed = 0x70fe43;
        let left = update(seed, a);
        assert_eq!(left, !a.iter().copied().fold(!seed, extend));
        let op = operator(b.len() as i64);
        assert_eq!(combine(left, update(0, b), op), update(seed, &buf));
    }
}

#[test]
fn generated_tables_match_serial_bit_operations() {
    let byte = byte_table();
    let words = word_tables();
    for i in 0..256 {
        let mut value = i as u32;
        for n in 1..=STRIDE {
            for _ in 0..8 {
                value = shift(value);
            }
            if n == 1 {
                assert_eq!(byte[i], value);
            }
            if STRIDE - n < words.len() {
                assert_eq!(words[STRIDE - n][i], value);
            }
        }
    }
    for (i, value) in powers().into_iter().enumerate() {
        assert_eq!(value, operator(1 << i));
    }
}
