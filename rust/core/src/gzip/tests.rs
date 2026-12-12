use super::*;

#[test]
fn mode_order() {
    for mode in [b"".as_slice(), b"b9", b"r+", b"w+", b"aG", b"rT", b"wG"] {
        assert!(Options::parse(mode).is_none());
    }
    let x = Options::parse(b"rbw5e3fNxhRFaGT?").unwrap();
    assert_eq!(x.access, Access::Append);
    assert!(x.cloexec && x.exclusive && x.nonblocking);
    assert_eq!((x.level, x.strategy, x.direct), (3, 4, 1));
    assert_eq!(Options::parse(b"rb").unwrap().direct, 1);
    assert_eq!(Options::parse(b"rG").unwrap().direct, -1);
}
