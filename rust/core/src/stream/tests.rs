use super::*;

#[test]
fn failed_requests_preserve_order_and_ownership() {
    let sizes = [(16, 2), (16, 2), (32, 2), (16, 4)];
    for fail in 0..=4 {
        let mut calls = 0;
        let buffers = acquire(sizes, |count, size| {
            let id = calls;
            assert_eq!(sizes[id], (count, size));
            calls += 1;
            (id != fail).then_some(id)
        });
        assert_eq!(calls, 4);
        let mut expected = (0..4).rev().filter(|&id| id != fail);
        release_all(buffers, |id| assert_eq!(expected.next(), Some(id)));
        assert_eq!(expected.next(), None);
    }
}
