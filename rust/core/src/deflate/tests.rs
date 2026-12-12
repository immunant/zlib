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

impl Default for Encoder {
    fn default() -> Self {
        Self {
            ins_h: 0,
            hash_size: 0,
            hash_bits: 0,
            hash_mask: 0,
            hash_shift: 0,
            block_start: 0,
            match_length: 0,
            prev_match: 0,
            match_available: 0,
            strstart: 0,
            match_start: 0,
            lookahead: 0,
            prev_length: 0,
            max_chain_length: 0,
            max_lazy_match: 0,
            level: 0,
            strategy: 0,
            good_match: 0,
            nice_match: 0,
            literals: [Node::default(); 573],
            distances: [Node::default(); 61],
            lengths: [Node::default(); 39],
            descriptors: [TreeDesc::default(); 3],
            bl_count: [0; 16],
            heap: [0; 573],
            heap_len: 0,
            heap_max: 0,
            depth: [0; 573],
            sym_offset: 0,
            lit_bufsize: 0,
            sym_next: 0,
            sym_end: 0,
            opt_len: 0,
            static_len: 0,
            matches: 0,
            insert: 0,
            bi_buf: 0,
            bi_valid: 0,
            bi_used: 0,
            high_water: 0,
            slid: 0,
        }
    }
}

#[test]
fn finish_with_one_byte_output() {
    use driver::*;
    struct Memory {
        input: &'static [u8],
        at: usize,
        output: [u8; 32],
        end: usize,
    }
    impl Buffers for Memory {
        fn string_byte(&self, _: bool, _: usize) -> u8 {
            unreachable!()
        }

        fn input(&self, n: usize) -> &[u8] {
            &self.input[self.at..self.at + n]
        }
        fn suffix(&self, n: usize) -> &[u8] {
            &self.input[self.at - n..self.at]
        }
        fn advance(&mut self, n: usize, copy: bool) {
            if copy {
                self.write(&self.input[self.at..self.at + n]);
            }
            self.at += n;
        }
        fn write(&mut self, data: &[u8]) {
            self.output[self.end..self.end + data.len()].copy_from_slice(data);
            self.end += data.len();
        }
    }
    struct Tables {
        window: [u8; 1024],
        prev: [u16; 512],
        head: [u16; 256],
    }
    impl Storage for Tables {
        fn history(&mut self, _: &mut Encoder, _: usize) -> history::History<'_> {
            history::History {
                width: 512,
                window: &mut self.window,
                prev: &mut self.prev,
                head: &mut self.head,
            }
        }
    }
    let mut encoder = Encoder::default();
    encoder.configure(&Config::new(6, 8, 9, 1, 0).unwrap());
    encoder.reset(false);
    let mut driver = Driver {
        encoder: &mut encoder,
        buf: &mut [0; 512],
        io: Memory {
            input: b"abc",
            at: 0,
            output: [0; 32],
            end: 0,
        },
        storage: Tables {
            window: [0; 1024],
            prev: [0; 512],
            head: [0; 256],
        },
        control: &mut Control {
            status: INIT,
            wrap: 1,
            last_flush: -2,
            w_size: 512,
            w_bits: 9,
            ..Control::default()
        },
        check: 1,
        total_in: 0,
        data_type: 2,
        room: 1,
        available: 3,
    };
    for _ in 0..32 {
        driver.room = 1;
        match driver.run(4, || None) {
            0 => continue,
            1 => {
                assert_eq!(
                    &driver.io.output[..driver.io.end],
                    &[0x18, 0x95, 75, 76, 74, 6, 0, 2, 77, 1, 39]
                );
                return;
            }
            code => panic!("unexpected status {code}"),
        }
    }
    panic!("no progress");
}
