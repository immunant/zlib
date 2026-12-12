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

use crate::stream::*;
use core::ffi::CStr;
use file::*;

#[derive(Default)]
struct Ram {
    buffers: [[u8; 32]; 3],
    disk: [u8; 32],
    offset: usize,
    stall: bool,
    fail: Option<Region>,
    allocations: [usize; 2],
    closed: bool,
}

impl Memory for Ram {
    fn allocate(&mut self, r: Region, n: usize) -> bool {
        if self.fail == Some(r) {
            return false;
        }
        assert!(n <= 32);
        self.allocations[r as usize] = n;
        true
    }
    fn grow(&mut self, n: usize) -> bool {
        self.allocate(Region::Input, n)
    }
    fn free(&mut self, r: Region) {
        self.allocations[r as usize] = 0;
    }
    fn copy(&mut self, from: Address, to: Address, n: usize) {
        let data = self.buffers[from.region as usize];
        self.buffers[to.region as usize][to.offset..to.offset + n]
            .copy_from_slice(&data[from.offset..from.offset + n]);
    }
    fn bytes(&self, from: Address, n: usize) -> &[u8] {
        &self.buffers[from.region as usize][from.offset..from.offset + n]
    }
    fn put(&mut self, to: Address, b: u8) {
        self.buffers[to.region as usize][to.offset] = b;
    }
    fn zero(&mut self, n: usize) {
        self.buffers[0][..n].fill(0);
    }
    fn clear_message(&mut self) {}
    fn message(&mut self, _: Message) -> bool {
        true
    }
}

impl Device for Ram {
    fn seek(&mut self, n: i64, origin: Origin) -> i64 {
        let base = match origin {
            Origin::Start => 0,
            Origin::Current => self.offset,
            Origin::End => 32,
        };
        self.offset = (base as i64 + n) as usize;
        self.offset as i64
    }
    fn read(&mut self, to: Address, n: u32) -> Result<u32, Failure> {
        let n = (n as usize).min(32 - self.offset);
        self.buffers[to.region as usize][to.offset..to.offset + n]
            .copy_from_slice(&self.disk[self.offset..self.offset + n]);
        self.offset += n;
        Ok(n as u32)
    }
    fn write(&mut self, from: Address, n: u32) -> Result<u32, Failure> {
        if self.stall {
            return Err(Failure::Again);
        }
        self.disk[self.offset..self.offset + n as usize].copy_from_slice(
            &self.buffers[from.region as usize][from.offset..from.offset + n as usize],
        );
        self.offset += n as usize;
        Ok(n)
    }
    fn failure(&self) -> Failure {
        Failure::Again
    }
    fn close(&mut self) -> bool {
        self.closed = true;
        true
    }
}

// Transparent reads initialize but never enter the decoder.
impl Session<Address> for Ram {
    fn start(&mut self, c: Codec) -> i32 {
        assert!(matches!(c, Codec::Decode { bits: 31 }));
        OK
    }
    fn end(&mut self, m: Mode) {
        assert!(m == Mode::Read);
    }
    fn step(&mut self, _: Mode, _: Address, _: Address, _: &mut Available, _: i32) -> i32 {
        unreachable!()
    }
}
impl Codecs for Ram {
    fn reset(&mut self, _: Mode) {
        unreachable!()
    }
    fn params(&mut self, _: i32, _: i32, _: Address, _: &mut u32) {
        unreachable!()
    }
    fn diagnostic(&self) -> Option<&'static CStr> {
        None
    }
}

fn ram(state: &mut State) -> File<'_, Ram> {
    assert_eq!(state.buffer(8), OK);
    File {
        state,
        cursor: Cursors::default(),
        io: Ram::default(),
    }
}

#[test]
fn transparent_seek_and_pushback() {
    let mut state = State::new(&Options::parse(b"r").unwrap());
    let mut file = ram(&mut state);
    file.io.disk[..8].copy_from_slice(b"abc\ndef\n");
    assert_eq!(file.get(), 97);
    assert_eq!(file.unget(88), 88);
    assert!(file.line(8));
    assert_eq!(&file.io.buffers[2][..5], b"Xbc\n\0");
    assert_eq!(file.seek(1, Origin::Start), 1);
    assert_eq!(file.get(), 98);
    assert_eq!(file.close(Some(Mode::Write)), None);
    assert!(!file.io.closed);
    assert_eq!(file.close(None), Some(OK));
    assert!(file.io.closed);
}

#[test]
fn stalled_write_preserves_pending_bytes() {
    let mut state = State::new(&Options::parse(b"wT").unwrap());
    let mut file = ram(&mut state);
    file.io.buffers[0].fill(255);
    file.io.buffers[2].fill(42);
    assert_eq!(file.seek(3, Origin::Start), 3);
    assert_eq!(file.flush(0), OK);
    file.io.stall = true;
    assert_eq!(file.write(20), 0);
    assert_eq!(file.io.allocations, [20, 0]);
    file.io.buffers[2].fill(21);
    file.io.stall = false;
    assert_eq!(file.flush(0), OK);
    assert_eq!(file.close(None), Some(OK));
    assert_eq!(&file.io.disk[..3], &[0; 3]);
    assert_eq!(&file.io.disk[3..23], &[42; 20]);
}

#[test]
fn allocation_failure_releases_both_regions() {
    for region in [Region::Input, Region::Output] {
        let mut state = State::new(&Options::parse(b"r").unwrap());
        let mut file = ram(&mut state);
        file.io.fail = Some(region);
        assert_eq!(file.read(1), -1);
        assert_eq!(file.state.err, MEM_ERROR);
        assert_eq!(file.io.allocations, [0, 0]);
    }
}

#[test]
fn failed_open_unwinds_in_reverse_order() {
    for failure in 0..=2 {
        let mut requested = 0;
        let mut released = 0;
        let result = open(
            b"r",
            128,
            |size| {
                assert_eq!(size, [128, 10][requested]);
                let slot = requested;
                requested += 1;
                (slot != failure).then_some(slot)
            },
            || 9,
            |_, _, _, _| false,
            |slot| {
                released += 1;
                assert_eq!(slot, failure - released);
            },
        );
        assert_eq!(result, None);
        assert_eq!(released, failure);
    }
    assert_eq!(message_size(usize::MAX, 1), None);
    assert_eq!(message_size(4, 3), Some(9));
}
