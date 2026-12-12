use super::*;

#[test]
fn fixed_tables_match_canonical_codes() {
    let lengths = entries::<288>(Alphabet::Lens);
    let distances = entries::<32>(Alphabet::Dists);
    assert_eq!(lengths[285].val, 258);
    assert_eq!(distances[29].val, 24577);
    assert_eq!(distances[30].op, 64);
    let mut lens = [8; 288];
    lens[144..256].fill(9);
    lens[256..280].fill(7);
    let mut table = [INVALID; 544];
    let mut work = [0; 288];
    assert_eq!(
        build(Alphabet::Lens, &lens, 9, &mut table, &mut work),
        Ok((9, 512))
    );
    // makefixed() normalizes the reserved length symbols 286 and 287.
    for code in &mut table[..512] {
        if matches!(code.op, 68 | 193) {
            code.op = 64;
        }
    }
    assert_eq!(
        build(Alphabet::Dists, &[5; 32], 6, &mut table[512..], &mut work),
        Ok((5, 32))
    );
    assert_eq!(table, fixed());
    assert_eq!(table, FIXED);
}

#[test]
fn malformed_and_degenerate_trees() {
    use Alphabet::*;
    use Error::*;
    let mut table = [Code::default(); 8];
    let mut work = [0; 288];
    assert_eq!(build(Dists, &[], 6, &mut table, &mut work), Ok((1, 2)));
    assert_eq!(table[..2], [INVALID; 2]);
    assert_eq!(build(Dists, &[0, 1], 6, &mut table, &mut work), Ok((1, 2)));
    assert_eq!(
        table[0],
        Code {
            op: 16,
            bits: 1,
            val: 2
        }
    );
    assert_eq!(table[1], INVALID);
    for lens in [&[1][..], &[1, 1, 1], &[2, 2], &[16], &[0; 20]] {
        assert_eq!(build(Codes, lens, 7, &mut table, &mut work), Err(Invalid));
    }
    assert_eq!(build(Lens, &[4; 16], 9, &mut table, &mut work), Err(Space));
    assert_eq!(build(Lens, &[4; 16], 2, &mut table, &mut work), Err(Space));
}

#[test]
fn nested_prefixes_and_replicated_leaves() {
    let mut table = [INVALID; 32];
    let lens = [1, 2, 3, 4, 5, 5];
    assert_eq!(
        build(Alphabet::Codes, &lens, 2, &mut table[..11], &mut [0; 288]),
        Err(Error::Space)
    );
    assert_eq!(
        build(Alphabet::Codes, &lens, 2, &mut table, &mut [0; 288]),
        Ok((2, 12))
    );
    for key in 0usize..32 {
        let mut code = table[key & 3];
        let mut width = code.bits;
        if code.op != 0 {
            code = table[code.val as usize + (key >> width)];
            width += code.bits;
        }
        let sym = key.trailing_ones() as usize;
        assert_eq!(code.val as usize, sym);
        assert_eq!(width as u16, lens[sym]);
    }
}
