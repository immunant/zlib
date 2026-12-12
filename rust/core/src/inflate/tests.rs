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
    use core::mem::MaybeUninit;
    struct Memory {
        at: usize,
        pushed: u32,
        output: [MaybeUninit<u8>; 256],
    }
    impl Callbacks for Memory {
        fn pull(&mut self) -> Option<u32> {
            Some(u32::from(self.at < 8))
        }
        fn buffers(&mut self, n: usize) -> (&[u8], &mut [MaybeUninit<u8>]) {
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
        output: [MaybeUninit::uninit(); 256],
    };
    let mut decoder = Inflate {
        wbits: 8,
        wsize: 256,
        ..Inflate::default()
    };
    assert_eq!(decoder.back(0, &mut io), crate::stream::BUFFER_ERROR);
    assert_eq!((io.at, io.pushed), (8, 3));
}
