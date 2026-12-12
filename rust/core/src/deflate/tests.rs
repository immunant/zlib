use super::*;

#[test]
fn bounds_saturate() {
    for n in [usize::MAX, usize::MAX - 12, usize::MAX - (usize::MAX >> 14)] {
        for config in [None, Some((15, 15, 6)), Some((12, 16, 1)), Some((15, 8, 0))] {
            assert_eq!(bound(n, config, 6), usize::MAX);
        }
    }
    assert_eq!(tight_bound(4096, 6), 4110);
    assert_eq!(bound(0, None, 0), 25);
    assert_eq!(bound(0, Some((9, 9, 6)), 0), 4);
    assert_eq!(bound(0, Some((9, 9, 0)), 0), 7);
}

#[test]
fn smallest_window_is_zlib_only() {
    assert_eq!(Config::new(-1, 8, 8, 8, 0).unwrap().width, 9);
    for bits in [i32::MIN, -8, 0, 24, i32::MAX] {
        assert!(Config::new(6, 8, bits, 8, 0).is_none());
    }
}

#[test]
fn slide_rebases_both_hash_tables() {
    let mut head = [0, 1, 32767, 32768, 32769, 65535];
    let mut prev = [65535, 32768, 32767, 7];
    history::History {
        width: 32768,
        window: &mut [],
        prev: &mut prev,
        head: &mut head,
    }
    .slide_hash();
    assert_eq!(head, [0, 0, 0, 0, 1, 32767]);
    assert_eq!(prev, [32767, 0, 0, 0]);
}
