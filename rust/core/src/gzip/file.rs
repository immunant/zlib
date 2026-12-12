//! File policy. All ranges are offsets in private buffers or in the range
//! supplied for this call. Only the private buffers survive a return.
use super::{Access, Options};
use crate::stream::*;
use core::ffi::CStr;

mod read;
mod write;

const ERRNO: i32 = -1;
const LIMIT: u32 = 1 << 30;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Method {
    Look,
    Copy,
    Gzip,
}

pub use crate::stream::Direction as Mode;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Region {
    Input,
    Output,
    Caller,
}

#[derive(Clone, Copy, Debug)]
pub struct Address {
    pub region: Region,
    pub offset: usize,
}

impl Address {
    fn at(self, n: usize) -> Self {
        Self {
            offset: self.offset + n,
            ..self
        }
    }
}
const INPUT: Address = Address {
    region: Region::Input,
    offset: 0,
};
const OUTPUT: Address = Address {
    region: Region::Output,
    offset: 0,
};
const CALLER: Address = Address {
    region: Region::Caller,
    offset: 0,
};

pub enum Origin {
    Start,
    Current,
    End,
}
pub enum Failure {
    Again,
    Other,
}

pub trait Device {
    fn seek(&mut self, offset: i64, origin: Origin) -> i64;
    fn read(&mut self, to: Address, n: u32) -> Result<u32, Failure>;
    fn write(&mut self, from: Address, n: u32) -> Result<u32, Failure>;
    fn failure(&self) -> Failure;
    fn close(&mut self) -> bool;
}

pub enum Message {
    System,
    Text(&'static CStr),
}

pub trait Memory {
    fn allocate(&mut self, region: Region, n: usize) -> bool;
    fn grow(&mut self, n: usize) -> bool;
    fn free(&mut self, region: Region);
    fn copy(&mut self, from: Address, to: Address, n: usize);
    fn bytes(&self, from: Address, n: usize) -> &[u8];
    fn put(&mut self, to: Address, byte: u8);
    fn zero(&mut self, n: usize);
    fn clear_message(&mut self);
    fn message(&mut self, text: Message) -> bool;
}

pub trait Codecs: Session<Address> {
    fn reset(&mut self, mode: Mode);
    fn params(&mut self, level: i32, strategy: i32, output: Address, room: &mut u32);
    fn diagnostic(&self) -> Option<&'static CStr>;
}

/// Persist only the logical state. Buffer ownership and the live codec
/// belong to the caller's implementation of the three resource traits.
#[repr(C)]
pub struct State {
    start: i64,
    skip: i64,
    pub mode: Mode,
    pub size: u32,
    want: u32,
    direct: i32,
    junk: i32,
    how: Method,
    again: bool,
    eof: bool,
    past: bool,
    level: i32,
    strategy: i32,
    reset: bool,
    pub err: i32,
}

#[derive(Default)]
pub struct Cursors {
    pub have: u32,
    pub next: usize,
    pub pos: i64,
    pub input: usize,
    pub output: usize,
    pub available: Available,
}

impl Cursors {
    fn take(&mut self, n: u32) {
        self.have -= n;
        self.next += n as usize;
        self.pos = self.pos.wrapping_add(n.into());
    }
}

pub struct File<'a, T> {
    pub state: &'a mut State,
    pub cursor: Cursors,
    pub io: T,
}

impl State {
    pub fn new(options: &Options) -> Self {
        Self {
            start: 0,
            skip: 0,
            mode: if options.access == Access::Read {
                Mode::Read
            } else {
                Mode::Write
            },
            size: 0,
            want: 8192,
            direct: options.direct,
            junk: -1,
            how: Method::Look,
            again: false,
            eof: false,
            past: false,
            level: options.level,
            strategy: options.strategy,
            reset: false,
            err: OK,
        }
    }

    pub fn opened(&mut self, access: Access, io: &mut impl Device) {
        match access {
            Access::Append => {
                io.seek(0, Origin::End);
            }
            Access::Read => self.start = io.seek(0, Origin::Current).max(0),
            Access::Write => {}
        }
    }

    pub fn buffer(&mut self, size: u32) -> i32 {
        if self.size != 0 || size.checked_mul(2).is_none() {
            return -1;
        }
        self.want = size.max(8);
        OK
    }
    pub fn tell(&self, pos: i64) -> i64 {
        pos.wrapping_add(if self.past { 0 } else { self.skip })
    }
    pub fn offset(&self, pos: i64, remaining: u32) -> i64 {
        if pos != -1 && self.mode == Mode::Read {
            pos.wrapping_sub(remaining.into())
        } else {
            pos
        }
    }
    pub fn eof(&self) -> bool {
        self.mode == Mode::Read && self.past
    }
}

impl<T: Device + Memory + Codecs> File<'_, T> {
    fn clear(&mut self) {
        self.io.clear_message();
        self.state.err = OK;
    }

    pub fn clear_error(&mut self) {
        if self.state.mode == Mode::Read {
            self.state.eof = false;
            self.state.past = false;
        }
        self.clear();
    }

    fn error(&mut self, code: i32, text: &'static CStr) {
        self.clear();
        if code != BUFFER_ERROR && !self.state.again {
            self.cursor.have = 0;
        }
        self.state.err = code;
        if code != MEM_ERROR
            && !self.io.message(if code == ERRNO {
                Message::System
            } else {
                Message::Text(text)
            })
        {
            self.state.err = MEM_ERROR;
        }
    }

    fn io_error(&mut self, failure: Failure) {
        self.state.again = matches!(failure, Failure::Again);
        self.error(ERRNO, c"");
    }

    fn ready(&mut self, mode: Mode) -> bool {
        let ok = self.state.err == OK
            || self.state.again
            || (mode == Mode::Read && self.state.err == BUFFER_ERROR);
        if self.state.mode != mode || !ok {
            return false;
        }
        self.clear();
        true
    }

    pub fn rewind(&mut self) -> i32 {
        if self.state.mode != Mode::Read
            || !matches!(self.state.err, OK | BUFFER_ERROR)
            || self.io.seek(self.state.start, Origin::Start) == -1
        {
            return -1;
        }
        self.cursor.have = 0;
        self.cursor.pos = 0;
        self.cursor.available.input = 0;
        self.state.how = Method::Look;
        self.state.junk = -1;
        self.state.reset = false;
        self.state.again = false;
        self.state.skip = 0;
        self.clear_error();
        OK
    }

    pub fn seek(&mut self, mut offset: i64, origin: Origin) -> i64 {
        if !matches!(self.state.err, OK | BUFFER_ERROR) {
            return -1;
        }
        match origin {
            Origin::Start => offset = offset.wrapping_sub(self.cursor.pos),
            Origin::Current => {
                offset = self.state.tell(offset);
                self.state.skip = 0;
            }
            Origin::End => return -1,
        }
        let target = self.cursor.pos.wrapping_add(offset);
        if self.state.mode == Mode::Read && self.state.how == Method::Copy && target >= 0 {
            if self.io.seek(
                offset.wrapping_sub(self.cursor.have.into()),
                Origin::Current,
            ) == -1
            {
                return -1;
            }
            self.cursor.have = 0;
            self.state.skip = 0;
            self.clear_error();
            self.cursor.available.input = 0;
            self.cursor.pos = target;
            return target;
        }
        if offset < 0 {
            if self.state.mode != Mode::Read || target < 0 || self.rewind() != OK {
                return -1;
            }
            offset = target;
        }
        if self.state.mode == Mode::Read {
            let n = offset.min(self.cursor.have.into()) as u32;
            self.cursor.take(n);
            offset -= i64::from(n);
        }
        self.state.skip = offset;
        target
    }

    fn initialize(&mut self) -> bool {
        if self.state.size != 0 {
            return true;
        }
        let size = self.state.want as usize;
        let ok = match self.state.mode {
            Mode::Read => {
                let input = self.io.allocate(Region::Input, size);
                let output = self.io.allocate(Region::Output, 2 * size);
                input && output && self.io.start(Codec::Decode { bits: 31 }) == OK
            }
            Mode::Write => {
                self.io.allocate(Region::Input, 2 * size)
                    && (self.state.direct != 0
                        || (self.io.allocate(Region::Output, size)
                            && self.io.start(Codec::Encode {
                                level: self.state.level,
                                bits: 31,
                                strategy: self.state.strategy,
                            }) == OK))
            }
        };
        if !ok {
            self.io.free(Region::Output);
            self.io.free(Region::Input);
            self.error(MEM_ERROR, c"");
            return false;
        }
        self.state.size = self.state.want;
        if self.state.mode == Mode::Write && self.state.direct == 0 {
            self.cursor.available.output = self.state.size;
            self.cursor.next = 0;
            self.cursor.output = 0;
        }
        true
    }

    fn step(&mut self, src: Address, dst: Address, flush: i32) -> i32 {
        let before = self.cursor.available;
        let rc = self.io.step(
            self.state.mode,
            src.at(self.cursor.input),
            dst.at(self.cursor.output),
            &mut self.cursor.available,
            flush,
        );
        self.cursor.input += (before.input - self.cursor.available.input) as usize;
        self.cursor.output += (before.output - self.cursor.available.output) as usize;
        rc
    }

    pub fn close(&mut self, mode: Option<Mode>) -> Option<i32> {
        if mode.is_some_and(|m| m != self.state.mode) {
            return None;
        }
        let mut rc = if self.state.mode == Mode::Write {
            self.finish()
        } else if self.state.err == BUFFER_ERROR {
            BUFFER_ERROR
        } else {
            OK
        };
        if self.state.size != 0 && (self.state.mode == Mode::Read || self.state.direct == 0) {
            self.io.end(self.state.mode);
        }
        self.io.free(Region::Output);
        self.io.free(Region::Input);
        self.clear();
        if !self.io.close() {
            rc = ERRNO;
        }
        Some(rc)
    }
}

/// Acquire the handle before inspecting mode, then copy the display path.
/// A caller-supplied descriptor transfers only on successful attachment.
pub fn open<T: Copy>(
    mode: &[u8],
    record_size: usize,
    mut allocate: impl FnMut(usize) -> Option<T>,
    path_length: impl FnOnce() -> usize,
    attach: impl FnOnce(T, T, usize, &Options) -> bool,
    mut free: impl FnMut(T),
) -> Option<T> {
    let record = allocate(record_size)?;
    let mut path = None;
    let result = Options::parse(mode).and_then(|options| {
        let len = path_length();
        if len >= isize::MAX as usize {
            return None;
        }
        path = allocate(len + 1);
        attach(record, path?, len, &options).then_some(record)
    });
    if result.is_none() {
        release_all([Some(record), path], &mut free);
    }
    result
}

pub fn message_size(path: usize, terminated_text: usize) -> Option<usize> {
    path.checked_add(2)?
        .checked_add(terminated_text)
        .filter(|&n| n <= isize::MAX as usize)
}

pub fn descriptor_size(int_bytes: usize) -> usize {
    7 + 3 * int_bytes
}
