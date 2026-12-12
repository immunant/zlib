//! Transparent and concatenated gzip reads.
use super::*;

impl<T: Device + Memory + Codecs> File<'_, T> {
    fn load(&mut self, to: Address, len: u32) -> (u32, bool) {
        self.state.again = false;
        let mut have = 0;
        loop {
            let want = (len - have).min(LIMIT);
            match self.io.read(to.at(have as usize), want) {
                Err(Failure::Again) if have != 0 => {
                    self.state.again = true;
                    break;
                }
                Err(failure) => {
                    self.io_error(failure);
                    return (have, false);
                }
                Ok(0) => {
                    self.state.eof = true;
                    break;
                }
                Ok(n) => {
                    have += n;
                    if have == len {
                        break;
                    }
                }
            }
        }
        (have, true)
    }

    fn avail(&mut self) -> bool {
        if !matches!(self.state.err, OK | BUFFER_ERROR) {
            return false;
        }
        if !self.state.eof {
            let n = self.cursor.available.input;
            if n != 0 {
                self.io.copy(INPUT.at(self.cursor.input), INPUT, n as usize);
            }
            let (got, ok) = self.load(INPUT.at(n as usize), self.state.size - n);
            if !ok {
                return false;
            }
            self.cursor.available.input += got;
            self.cursor.input = 0;
        }
        true
    }

    fn member(&mut self, junk: i32) {
        self.io.reset(Mode::Read);
        self.state.how = Method::Gzip;
        self.state.junk = junk;
        self.state.direct = 0;
    }

    fn look(&mut self) -> bool {
        if !self.initialize() {
            return false;
        }
        if self.state.direct == -1 || self.state.junk == 0 {
            self.member(i32::from(self.state.junk != -1));
            return true;
        }
        if !self.avail() {
            return false;
        }
        let n = self.cursor.available.input;
        if n == 0 || (self.state.again && n < 4) {
            return true;
        }
        let p = INPUT.at(self.cursor.input);
        if n >= 4 && matches!(self.io.bytes(p, 4), [31, 139, 8, 0..=31]) {
            self.member(1);
        } else {
            self.cursor.next = 0;
            self.io.copy(p, OUTPUT, n as usize);
            self.cursor.have = n;
            self.cursor.available.input = 0;
            self.state.how = Method::Copy;
        }
        true
    }

    fn decompress(&mut self, dest: Address, len: u32) -> bool {
        self.cursor.output = 0;
        self.cursor.available.output = len;
        let mut rc = OK;
        while self.cursor.available.output != 0 {
            if self.cursor.available.input == 0 && !self.avail() {
                rc = self.state.err;
                break;
            }
            if self.cursor.available.input == 0 {
                if !self.state.again {
                    self.error(BUFFER_ERROR, c"unexpected end of file");
                }
                break;
            }
            rc = self.step(INPUT, dest, 0);
            if self.cursor.available.output < len {
                self.state.junk = 0;
            }
            match rc {
                END => {
                    self.state.junk = 0;
                    self.state.how = Method::Look;
                    rc = OK;
                    break;
                }
                STREAM_ERROR | NEED_DICT => {
                    self.error(STREAM_ERROR, c"internal error: inflate stream corrupt");
                    break;
                }
                MEM_ERROR => {
                    self.error(MEM_ERROR, c"");
                    break;
                }
                DATA_ERROR => {
                    if self.state.junk == 1 {
                        self.cursor.available.input = 0;
                        self.state.eof = true;
                        self.state.how = Method::Look;
                        rc = OK;
                    } else {
                        self.error(
                            DATA_ERROR,
                            self.io.diagnostic().unwrap_or(c"compressed data error"),
                        );
                    }
                    break;
                }
                _ => {}
            }
        }
        self.cursor.have = len - self.cursor.available.output;
        self.cursor.next = 0;
        rc == OK
    }

    fn fetch(&mut self) -> bool {
        loop {
            match self.state.how {
                Method::Look => {
                    if !self.look() {
                        return false;
                    }
                    if self.state.how == Method::Look {
                        return true;
                    }
                }
                Method::Copy => {
                    let (n, ok) = self.load(OUTPUT, self.state.size * 2);
                    self.cursor.have = n;
                    self.cursor.next = 0;
                    return ok;
                }
                Method::Gzip => {
                    if !self.decompress(OUTPUT, self.state.size * 2) {
                        return false;
                    }
                }
            }
            if self.cursor.have != 0 || self.exhausted() {
                return true;
            }
        }
    }

    fn exhausted(&self) -> bool {
        self.state.eof && self.cursor.available.input == 0
    }

    fn skip_bytes(&mut self) -> bool {
        while self.state.skip != 0 {
            if self.cursor.have != 0 {
                let n = self.state.skip.min(self.cursor.have.into()) as u32;
                self.cursor.take(n);
                self.state.skip -= i64::from(n);
            } else if self.exhausted() {
                break;
            } else if !self.fetch() {
                return false;
            }
        }
        true
    }

    fn read_data(&mut self, len: usize) -> usize {
        if len == 0 || !self.skip_bytes() {
            return 0;
        }
        let mut got = 0;
        while got < len {
            let n = (len - got).min(u32::MAX as usize) as u32;
            let dst = CALLER.at(got);
            if self.cursor.have != 0 {
                let count = n.min(self.cursor.have);
                self.io
                    .copy(OUTPUT.at(self.cursor.next), dst, count as usize);
                self.cursor.take(count);
                got += count as usize;
                if self.state.err != OK {
                    break;
                }
            } else if self.exhausted() {
                break;
            } else if self.state.how == Method::Look || n < self.state.size * 2 {
                if !self.fetch() && self.cursor.have == 0 {
                    break;
                }
            } else {
                let (count, ok) = if self.state.how == Method::Copy {
                    self.load(dst, n)
                } else {
                    let ok = self.decompress(dst, n);
                    let count = self.cursor.have;
                    self.cursor.have = 0;
                    (count, ok)
                };
                got += count as usize;
                self.cursor.pos = self.cursor.pos.wrapping_add(count.into());
                if !ok {
                    break;
                }
            }
        }
        if got < len && self.state.eof {
            self.state.past = true;
        }
        got
    }

    pub fn read(&mut self, len: u32) -> i32 {
        if !self.ready(Mode::Read) {
            return -1;
        }
        if len > i32::MAX as u32 {
            self.error(STREAM_ERROR, c"request does not fit in an int");
            return -1;
        }
        let n = self.read_data(len as usize);
        if n == 0 {
            if !matches!(self.state.err, OK | BUFFER_ERROR) {
                return -1;
            }
            if self.state.again {
                self.io_error(self.io.failure());
                return -1;
            }
        }
        n as i32
    }

    pub fn read_items(&mut self, size: usize, count: usize) -> usize {
        if !self.ready(Mode::Read) {
            return 0;
        }
        let Some(len) = size.checked_mul(count) else {
            self.error(STREAM_ERROR, c"request does not fit in a size_t");
            return 0;
        };
        if len == 0 {
            0
        } else {
            self.read_data(len) / size
        }
    }

    pub fn get(&mut self) -> i32 {
        if !self.ready(Mode::Read) {
            return -1;
        }
        if self.cursor.have != 0 {
            let byte = self.io.bytes(OUTPUT.at(self.cursor.next), 1)[0];
            self.cursor.take(1);
            return byte.into();
        }
        if self.read_data(1) == 1 {
            self.io.bytes(CALLER, 1)[0].into()
        } else {
            -1
        }
    }

    pub fn unget(&mut self, ch: i32) -> i32 {
        if self.state.mode != Mode::Read {
            return -1;
        }
        if self.state.how == Method::Look && self.cursor.have == 0 {
            self.look();
        }
        if !self.ready(Mode::Read) || !self.skip_bytes() || ch < 0 {
            return -1;
        }
        let capacity = self.state.size * 2;
        if self.cursor.have == capacity {
            self.error(DATA_ERROR, c"out of room to push characters");
            return -1;
        }
        if self.cursor.have == 0 {
            self.cursor.next = capacity as usize;
        } else if self.cursor.next == 0 {
            self.cursor.next = (capacity - self.cursor.have) as usize;
            self.io.copy(
                OUTPUT,
                OUTPUT.at(self.cursor.next),
                self.cursor.have as usize,
            );
        }
        self.cursor.next -= 1;
        self.io.put(OUTPUT.at(self.cursor.next), ch as u8);
        self.cursor.have += 1;
        self.cursor.pos = self.cursor.pos.wrapping_sub(1);
        self.state.past = false;
        ch
    }

    pub fn line(&mut self, len: i32) -> bool {
        if len < 1 || !self.ready(Mode::Read) || !self.skip_bytes() {
            return false;
        }
        let mut got = 0;
        let limit = len as usize - 1;
        while got < limit {
            if self.cursor.have == 0 && !self.fetch() {
                break;
            }
            if self.cursor.have == 0 {
                self.state.past = true;
                break;
            }
            let max = (limit - got).min(self.cursor.have as usize);
            let from = OUTPUT.at(self.cursor.next);
            let end = self.io.bytes(from, max).iter().position(|&b| b == b'\n');
            let n = end.map_or(max, |i| i + 1);
            self.io.copy(from, CALLER.at(got), n);
            self.cursor.take(n as u32);
            got += n;
            if end.is_some() {
                break;
            }
        }
        if got == 0 {
            return false;
        }
        self.io.put(CALLER.at(got), 0);
        true
    }

    pub fn direct(&mut self) -> bool {
        if self.state.mode == Mode::Read && self.state.how == Method::Look && self.cursor.have == 0
        {
            self.look();
        }
        self.state.direct == 1
    }
}
