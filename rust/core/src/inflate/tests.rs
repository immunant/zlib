use super::sync_search;
use super::{Code, Inflate, Mode};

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

impl Default for Inflate {
    fn default() -> Self {
        Self {
            mode: Mode::Head,
            last: 0,
            wrap: 0,
            havedict: 0,
            flags: 0,
            dmax: 0,
            check: 0,
            total: 0,
            wbits: 0,
            wsize: 0,
            whave: 0,
            wnext: 0,
            hold: 0,
            bits: 0,
            length: 0,
            offset: 0,
            extra: 0,
            lencode: 0,
            distcode: 0,
            lenbits: 0,
            distbits: 0,
            ncode: 0,
            nlen: 0,
            ndist: 0,
            have: 0,
            next: 0,
            lens: [0; 320],
            work: [0; 288],
            codes: [Code::default(); 852 + 592],
            sane: 0,
            back: 0,
            was: 0,
        }
    }
}

#[test]
fn callback_failure_after_partial_window() {
    use super::{decode::Progress, driver::Callbacks};

    struct Memory {
        at: usize,
        pushed: u32,
        output: [u8; 256],
    }
    impl Callbacks for Memory {
        type Byte = u8;
        fn pull(&mut self) -> Option<u32> {
            Some(u32::from(self.at < 8))
        }
        fn buffers(&mut self, n: usize) -> (&[u8], &mut [u8]) {
            let raw = b"\x01\x03\x00\xfc\xffabc";
            (&raw[self.at..self.at + n], &mut self.output)
        }
        fn advance(&mut self, p: &Progress, _: u32) {
            self.at += p.read;
        }
        fn push(&mut self, count: u32) -> Option<bool> {
            self.pushed += count;
            Some(false)
        }
        fn finish(&mut self, n: u32) {
            assert_eq!(n, 0);
        }
    }
    let mut io = Memory {
        at: 0,
        pushed: 0,
        output: [0; 256],
    };
    let mut decoder = Inflate {
        wbits: 8,
        wsize: 256,
        ..Inflate::default()
    };
    assert_eq!(decoder.back(0, &mut io), crate::stream::BUFFER_ERROR);
    assert_eq!(&io.output[..3], b"abc");
    assert_eq!((io.at, io.pushed), (8, 3));
}

#[test]
fn decode_across_output_buffers() {
    use super::driver::{Buffers, Update, Window};
    use crate::stream::{END, OK};
    struct Memory<'a> {
        input: &'a [u8],
        output: &'a mut [u8],
    }
    impl Buffers for Memory<'_> {
        type Byte = u8;
        fn input(&self, offset: usize) -> &[u8] {
            &self.input[offset..]
        }
        fn split(&mut self, offset: usize) -> (&[u8], &mut [u8]) {
            (&self.input[offset..], self.output)
        }
        fn produced(&self, n: usize) -> &[u8] {
            &self.output[..n]
        }
    }
    struct Storage([u8; 512]);
    impl Window for Storage {
        type Byte = u8;
        fn history(&self, n: usize) -> &[u8] {
            &self.0[..n]
        }
        fn reserve(&mut self, size: u32) -> Option<&mut [u8]> {
            self.0.get_mut(..size as usize)
        }
    }
    let mut decoder = Inflate::default();
    decoder.configure(9, || {}).unwrap();
    let mut history = Storage([0; 512]);
    let input = [0x18, 0x95, 75, 76, 74, 6, 0, 2, 77, 1, 39];
    let mut offset = 0;
    let mut result = [0; 3];
    for (i, slot) in result.iter_mut().enumerate() {
        let mut io = Memory {
            input: &input[offset..],
            output: core::slice::from_mut(slot),
        };
        let status = decoder.process(
            &mut io,
            &mut history,
            0,
            1,
            |_| {},
            |update| {
                if let Update::Cursors(p, _) = update {
                    offset += p.read;
                    assert_eq!(p.written, 1);
                }
            },
        );
        assert_eq!(status, if i == 2 { END } else { OK });
    }
    assert_eq!(&result, b"abc");
    assert_eq!(offset, input.len());
}
