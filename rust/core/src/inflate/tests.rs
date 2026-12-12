use super::sync_search;

#[test]
fn split_sync_markers() {
    // Exhaust all strings of length eight over the three byte classes,
    // including multiple markers and overlapping prefixes.
    for mut pattern in 0..3usize.pow(8) {
        let mut data = [12; 24];
        for byte in &mut data[8..16] {
            *byte = [0, 255, 42][pattern % 3];
            pattern /= 3;
        }
        let expected = data.windows(4).position(|w| w == [0, 0, 255, 255]);
        for split in 0..=data.len() {
            let mut have = 0;
            let mut used = sync_search(&mut have, &data[..split]);
            used += sync_search(&mut have, &data[split..]);
            assert_eq!(used, expected.map_or(data.len(), |n| n + 4));
            assert_eq!(have == 4, expected.is_some());
        }
    }
}
