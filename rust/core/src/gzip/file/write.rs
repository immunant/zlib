//! Gzip buffering, member completion and stalled writes.
use super::*;

impl<T: Device + Memory + Codecs> File<'_, T> {
    fn send(&mut self, src: Address, count: u32) -> Option<u32> {
        self.state.again = false;
        match self.io.write(src, count.min(LIMIT)) {
            Ok(n) => Some(n),
            Err(failure) => {
                self.io_error(failure);
                None
            }
        }
    }

    fn pump(&mut self, src: Address, flush: i32) -> bool {
        if !self.initialize() {
            return false;
        }
        if self.state.direct != 0 {
            while self.cursor.available.input != 0 {
                let Some(n) = self.send(src.at(self.cursor.input), self.cursor.available.input)
                else {
                    return false;
                };
                self.cursor.available.input -= n;
                self.cursor.input += n as usize;
            }
            return true;
        }
        if self.state.reset {
            if self.cursor.available.input == 0 && flush == 0 {
                return true;
            }
            self.io.reset(Mode::Write);
            self.state.reset = false;
        }
        let mut rc = OK;
        loop {
            if self.cursor.available.output == 0 || (flush != 0 && (flush != 4 || rc == END)) {
                while self.cursor.output > self.cursor.next {
                    let count = self.cursor.output - self.cursor.next;
                    let Some(n) = self.send(OUTPUT.at(self.cursor.next), count as u32) else {
                        return false;
                    };
                    self.cursor.next += n as usize;
                }
                if self.cursor.available.output == 0 {
                    self.cursor.available.output = self.state.size;
                    self.cursor.output = 0;
                    self.cursor.next = 0;
                }
            }
            let before = self.cursor.available.output;
            rc = self.step(src, OUTPUT, flush);
            if rc == STREAM_ERROR {
                self.error(STREAM_ERROR, c"internal error: deflate stream corrupt");
                return false;
            }
            if self.cursor.available.output == before {
                break;
            }
        }
        if flush == 4 {
            self.state.reset = true;
        }
        true
    }

    fn zero(&mut self) -> bool {
        if self.state.skip == 0 {
            return true;
        }
        if (self.cursor.available.input != 0 && !self.pump(INPUT, 0)) || !self.initialize() {
            return false;
        }
        // The first chunk is the largest. Reuse its initialized prefix.
        self.io
            .zero(self.state.skip.min(self.state.size.into()) as usize);
        while self.state.skip > 0 {
            let n = self.state.skip.min(self.state.size.into()) as u32;
            self.cursor.input = 0;
            self.cursor.available.input = n;
            let ok = self.pump(INPUT, 0);
            let used = i64::from(n - self.cursor.available.input);
            self.cursor.pos = self.cursor.pos.wrapping_add(used);
            self.state.skip -= used;
            if !ok {
                return false;
            }
        }
        true
    }

    pub(super) fn finish(&mut self) -> i32 {
        let mut rc = if self.zero() { OK } else { self.state.err };
        if !self.pump(INPUT, 4) {
            rc = self.state.err;
        }
        rc
    }

    fn write_data(&mut self, len: usize) -> usize {
        if len == 0 || !self.initialize() || !self.zero() {
            return 0;
        }
        let mut left = len;
        if len < self.state.size as usize {
            while left != 0 {
                if self.cursor.available.input == 0 {
                    self.cursor.input = 0;
                }
                let have = self.cursor.input + self.cursor.available.input as usize;
                let n = left.min((self.state.size as usize).saturating_sub(have));
                if n != 0 {
                    self.io.copy(CALLER.at(len - left), INPUT.at(have), n);
                    self.cursor.available.input += n as u32;
                    self.cursor.pos = self.cursor.pos.wrapping_add(n as i64);
                    left -= n;
                }
                if left != 0 && !self.pump(INPUT, 0) {
                    return if self.state.again { len - left } else { 0 };
                }
            }
        } else {
            if self.cursor.available.input != 0 && !self.pump(INPUT, 0) {
                return 0;
            }
            self.cursor.input = 0;
            while left != 0 {
                let chunk = left.min(u32::MAX as usize) as u32;
                self.cursor.available.input = chunk;
                let ok = self.pump(CALLER, 0);
                let n = chunk - self.cursor.available.input;
                self.cursor.pos = self.cursor.pos.wrapping_add(n.into());
                left -= n as usize;
                if !ok {
                    // The caller regains its input on return. Save the unread
                    // suffix for a later flush, even on a nonblocking descriptor.
                    let pending = self.cursor.available.input as usize;
                    if pending > 2 * self.state.size as usize && !self.io.grow(pending) {
                        self.cursor.available.input = 0;
                        self.cursor.input = 0;
                        self.state.again = false;
                        self.error(MEM_ERROR, c"");
                        return 0;
                    }
                    self.io.copy(CALLER.at(self.cursor.input), INPUT, pending);
                    self.cursor.input = 0;
                    return if self.state.again { len - left } else { 0 };
                }
            }
            self.cursor.input = 0;
        }
        len
    }

    pub fn write(&mut self, len: u32) -> i32 {
        if !self.ready(Mode::Write) {
            return 0;
        }
        if len > i32::MAX as u32 {
            self.error(DATA_ERROR, c"requested length does not fit in int");
            return 0;
        }
        self.write_data(len as usize) as i32
    }

    pub fn write_items(&mut self, size: usize, count: usize) -> usize {
        if !self.ready(Mode::Write) {
            return 0;
        }
        let Some(len) = size.checked_mul(count) else {
            self.error(STREAM_ERROR, c"request does not fit in a size_t");
            return 0;
        };
        if len == 0 {
            0
        } else {
            self.write_data(len) / size
        }
    }

    pub fn put(&mut self, byte: u8) -> i32 {
        if !self.ready(Mode::Write) {
            return -1;
        }
        if self.write_data(1) == 1 {
            byte.into()
        } else {
            -1
        }
    }

    pub fn puts(&mut self, length: impl FnOnce() -> usize) -> i32 {
        if !self.ready(Mode::Write) {
            return -1;
        }
        let len = length();
        if len > i32::MAX as usize {
            self.error(STREAM_ERROR, c"string length does not fit in int");
            return -1;
        }
        let n = self.write_data(len);
        if n == 0 && len != 0 { -1 } else { n as i32 }
    }

    pub fn flush(&mut self, flush: i32) -> i32 {
        if !self.ready(Mode::Write) || !(0..=4).contains(&flush) {
            return STREAM_ERROR;
        }
        if self.zero() {
            self.pump(INPUT, flush);
        }
        self.state.err
    }

    pub fn params(&mut self, level: i32, strategy: i32) -> i32 {
        if self.state.direct != 0 || !self.ready(Mode::Write) {
            return STREAM_ERROR;
        }
        if level == self.state.level && strategy == self.state.strategy {
            return OK;
        }
        if !self.zero() {
            return self.state.err;
        }
        if self.state.size != 0 {
            if self.cursor.available.input != 0 && !self.pump(INPUT, 5) {
                return self.state.err;
            }
            let before = self.cursor.available.output;
            self.io.params(
                level,
                strategy,
                OUTPUT.at(self.cursor.output),
                &mut self.cursor.available.output,
            );
            self.cursor.output += (before - self.cursor.available.output) as usize;
        }
        self.state.level = level;
        self.state.strategy = strategy;
        OK
    }

    // Reserve the second half for the variadic formatter.
    fn vacate(&mut self) -> bool {
        if self.cursor.available.input == 0 {
            self.cursor.input = 0;
            return true;
        }
        let end = self.cursor.input + self.cursor.available.input as usize;
        if end > self.state.size as usize {
            self.pump(INPUT, 0);
            if self.cursor.available.input != 0 {
                self.io.copy(
                    INPUT.at(self.cursor.input),
                    INPUT,
                    self.cursor.available.input as usize,
                );
            }
            self.cursor.input = 0;
        }
        self.cursor.available.input <= self.state.size
    }

    pub fn format_begin(&mut self) -> Result<(usize, i32), i32> {
        if !self.ready(Mode::Write) {
            return Err(STREAM_ERROR);
        }
        if !self.initialize() || !self.zero() {
            return Err(self.state.err);
        }
        if !self.vacate() && self.state.again {
            self.error(BUFFER_ERROR, c"stalled write on gzprintf");
            return Err(self.state.err);
        }
        if self.state.err != OK && !self.state.again {
            return Err(self.state.err);
        }
        Ok((
            self.cursor.input + self.cursor.available.input as usize,
            self.state.size as i32,
        ))
    }

    pub fn format_end(&mut self, len: i32) -> i32 {
        if len <= 0 || len as u32 >= self.state.size {
            return 0;
        }
        self.cursor.available.input += len as u32;
        self.cursor.pos = self.cursor.pos.wrapping_add(len.into());
        self.vacate();
        if self.state.err != OK && !self.state.again {
            self.state.err
        } else {
            len
        }
    }
}
