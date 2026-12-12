//! Public deflate stream driver, adapted from deflate.c.
use super::*;
use core::slice;
use zlib_core::{adler, crc, deflate::encode::Step};

const OS: u8 = if cfg!(windows) {
    10
} else if cfg!(target_vendor = "apple") {
    19
} else {
    3
};
const EXTRA: i32 = 69;
const NAME: i32 = 73;
const COMMENT: i32 = 91;
const HCRC: i32 = 103;

// Constructed only by deflate with validated stream cursors. Caller buffers
// may overlap for in-place use, so borrow input only between output writes.
struct Driver<'a> {
    state: &'a mut State,
    buf: &'a mut [u8],
    s: *mut Stream,
}

impl Driver<'_> {
    fn room(&self) -> u32 {
        // SAFETY: The driver owns the public stream during this call.
        unsafe { (*self.s).avail_out }
    }

    fn available(&self) -> u32 {
        // SAFETY: The driver owns the public stream during this call.
        unsafe { (*self.s).avail_in }
    }

    fn error(&self, rc: i32) -> i32 {
        // SAFETY: The stream is writable and zError returns static storage.
        unsafe {
            (*self.s).msg = crate::zError(rc);
        }
        rc
    }

    fn consume(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        // SAFETY: n bytes were just read by the encoder from the current
        // input. Checksum them before the next output write.
        unsafe {
            let s = self.s;
            let data = slice::from_raw_parts((*s).next_in, n);
            match self.state.wrap {
                1 => (*s).adler = adler::update((*s).adler as u32, data).into(),
                2 => (*s).adler = crc::update((*s).adler as u32, data).into(),
                _ => {}
            }
            (*s).next_in = (*s).next_in.add(n);
            (*s).avail_in -= n as u32;
            (*s).total_in = (*s).total_in.wrapping_add(n as c_ulong);
        }
    }

    fn drain(&mut self) -> bool {
        let st = &mut self.state;
        if st.encoder.bi_valid >= 8 {
            st.pending = st.encoder.flush_bits(self.buf, st.pending as usize) as c_ulong;
        }
        // SAFETY: The pending slice is initialized and independent of
        // caller output. The stream grants avail_out writable bytes.
        unsafe {
            let s = self.s;
            let n = st.pending.min((*s).avail_out.into()) as usize;
            let start = st.pending_out;
            let src = &self.buf[start..start + n];
            ptr::copy_nonoverlapping(src.as_ptr(), (*s).next_out, n);
            (*s).next_out = (*s).next_out.add(n);
            (*s).total_out = (*s).total_out.wrapping_add(n as c_ulong);
            (*s).avail_out -= n as u32;
            st.pending -= n as c_ulong;
            st.pending_out = if st.pending == 0 { 0 } else { start + n };
        }
        st.pending == 0
    }

    fn append(&mut self, data: &[u8]) {
        let i = self.state.pending as usize;
        self.buf[i..i + data.len()].copy_from_slice(data);
        self.state.pending += data.len() as c_ulong;
    }

    fn header(&mut self) -> bool {
        let s = self.s;
        let level = self.state.encoder.level;
        let fast = level < 2 || self.state.encoder.strategy >= 2;
        let xflags = if level == 9 {
            2
        } else if fast {
            4
        } else {
            0
        };
        // SAFETY: The owner lends the stream exclusively. For custom gzip
        // headers the caller retains each indicated field, extra bytes
        // and NUL-terminated strings until the header has been written.
        unsafe {
            if self.state.status == INIT {
                self.state.status = BUSY;
                if self.state.wrap == 0 {
                    return true;
                }
                let flags = if fast {
                    0
                } else if level < 6 {
                    1
                } else if level == 6 {
                    2
                } else {
                    3
                };
                let dict = self.state.encoder.strstart != 0;
                let mut head = ((8 + ((self.state.w_bits - 8) << 4)) << 8)
                    | (flags << 6)
                    | ((dict as u32) << 5);
                head += 31 - head % 31;
                self.append(&(head as u16).to_be_bytes());
                if dict {
                    self.append(&((*s).adler as u32).to_be_bytes());
                }
                (*s).adler = 1;
                return self.drain();
            }
            let h = self.state.header;
            if self.state.status == GZIP {
                (*s).adler = 0;
                if h.is_null() {
                    self.append(&[31, 139, 8, 0, 0, 0, 0, 0, xflags, OS]);
                    self.state.status = BUSY;
                    return self.drain();
                }
                let flags = u8::from((*h).text != 0)
                    | (u8::from((*h).hcrc != 0) << 1)
                    | (u8::from(!(*h).extra.is_null()) << 2)
                    | (u8::from(!(*h).name.is_null()) << 3)
                    | (u8::from(!(*h).comment.is_null()) << 4);
                self.append(&[31, 139, 8, flags]);
                self.append(&((*h).time as u32).to_le_bytes());
                self.append(&[xflags, (*h).os as u8]);
                if !(*h).extra.is_null() {
                    self.append(&((*h).extra_len as u16).to_le_bytes());
                }
                if (*h).hcrc != 0 {
                    (*s).adler = crc::update(0, &self.buf[..self.state.pending as usize]).into();
                }
                self.state.gzindex = 0;
                self.state.status = EXTRA;
            }
            if h.is_null() {
                return false;
            }
            while self.state.status != HCRC {
                let (src, next) = match self.state.status {
                    EXTRA => ((*h).extra, NAME),
                    NAME => ((*h).name, COMMENT),
                    _ => ((*h).comment, HCRC),
                };
                if !src.is_null() {
                    loop {
                        let i = self.state.gzindex as usize;
                        let start = self.state.pending as usize;
                        let space = self.buf.len() - start;
                        let done = if self.state.status == EXTRA {
                            let left = ((*h).extra_len as u16 as usize).saturating_sub(i);
                            let n = space.min(left);
                            if n > 0 {
                                self.append(slice::from_raw_parts(src.add(i), n));
                            }
                            n == left
                        } else {
                            let mut done = false;
                            for j in 0..space {
                                let byte = *src.add(i + j);
                                self.buf[start + j] = byte;
                                self.state.pending += 1;
                                if byte == 0 {
                                    done = true;
                                    break;
                                }
                            }
                            done
                        };
                        let end = self.state.pending as usize;
                        self.state.gzindex += (end - start) as c_ulong;
                        if (*h).hcrc != 0 && end > start {
                            (*s).adler =
                                crc::update((*s).adler as u32, &self.buf[start..end]).into();
                        }
                        if done {
                            break;
                        }
                        if !self.drain() {
                            return false;
                        }
                    }
                }
                self.state.gzindex = 0;
                self.state.status = next;
            }
            if (*h).hcrc != 0 {
                if self.state.pending as usize + 2 > self.buf.len() && !self.drain() {
                    return false;
                }
                self.append(&((*s).adler as u16).to_le_bytes());
                (*s).adler = 0;
            }
            self.state.status = BUSY;
            self.drain()
        }
    }

    fn stored(&mut self, flush: i32) -> Step {
        let s = self.s;
        let initial = self.available();
        let mut last = false;
        // SAFETY: Direct blocks are limited by both cursors and 65535
        // bytes. History is exclusive, with all bytes through strstart
        // initialized. No input reference spans an output write.
        unsafe {
            while !last {
                let room = self.room();
                let avail = self.available();
                let (e, h) = history::history(self.state, 0);
                let Some((head, old, new, end)) = e.direct(&h, self.buf, avail, room, flush) else {
                    break;
                };
                last = end;
                let out = (*s).next_out;
                ptr::copy_nonoverlapping(self.buf.as_ptr(), out, head);
                if old != 0 {
                    let start = e.block_start as usize;
                    let bytes = &h.window[start..start + old];
                    ptr::copy_nonoverlapping(bytes.as_ptr(), out.add(head), old);
                    e.block_start += old as core::ffi::c_long;
                }
                if new != 0 {
                    let src = (*s).next_in;
                    self.consume(new);
                    ptr::copy(src, out.add(head + old), new);
                }
                let written = head + old + new;
                (*s).next_out = out.add(written);
                (*s).avail_out -= written as u32;
                (*s).total_out = (*s).total_out.wrapping_add(written as c_ulong);
            }
            let used = initial - self.available();
            if used != 0 {
                let n = used.min(self.state.w_size) as usize;
                let suffix = slice::from_raw_parts((*s).next_in.sub(n), n);
                let (e, mut h) = history::history(self.state, n);
                e.remember(&mut h, suffix);
            }
            if last {
                self.state.encoder.bi_used = 8;
                return Step::Last;
            }
            let e = &self.state.encoder;
            if flush != 0
                && flush != 4
                && self.available() == 0
                && e.block_start == e.strstart as core::ffi::c_long
            {
                return Step::Done;
            }
            let n = self.available().min(65537) as usize;
            let input = if n == 0 {
                &[]
            } else {
                slice::from_raw_parts((*s).next_in, n)
            };
            let (e, mut h) = history::history(self.state, n);
            let (read, pending, last) = e.buffered(&mut h, self.buf, input, flush);
            self.consume(read);
            self.state.pending = pending as c_ulong;
            if pending != 0 {
                self.drain();
            }
            if last {
                self.state.encoder.bi_used = 8;
                self.state.status = FINISH;
            }
            Step::Input
        }
    }

    fn compress(&mut self, flush: i32) -> Step {
        if self.state.encoder.level == 0 {
            return self.stored(flush);
        }
        loop {
            let n = self.available() as usize;
            let size = n.min(isize::MAX as usize);
            // SAFETY: The input cursors cover size bytes, disjoint from
            // the private window and symbol buffer. data_type belongs to
            // the stream. End all three borrows before draining output.
            let (read, step, pending) = unsafe {
                let input = if size == 0 {
                    &[]
                } else {
                    slice::from_raw_parts((*self.s).next_in, size)
                };
                let (e, mut h) = history::history(self.state, size);
                let (read, step) =
                    e.encode(&mut h, self.buf, input, if n == size { flush } else { 0 });
                let pending = if step == Step::Input || (step == Step::Done && e.sym_next == 0) {
                    0
                } else {
                    e.emit(&h, self.buf, step == Step::Last, &mut (*self.s).data_type)
                };
                (read, step, pending)
            };
            self.consume(read);
            if step == Step::Input && size < n {
                continue;
            }
            if pending != 0 {
                self.state.pending = pending as c_ulong;
                self.drain();
                if self.room() == 0 {
                    if step == Step::Last {
                        self.state.status = FINISH;
                    }
                    return Step::Input;
                }
            }
            if step != Step::Full {
                return step;
            }
        }
    }

    fn run(&mut self, flush: i32) -> i32 {
        let old = self.state.last_flush;
        self.state.last_flush = flush;
        let rank = |f: i32| if f == 5 { 1 } else { 2 * f };
        if self.state.pending != 0 {
            self.drain();
            if self.room() == 0 {
                self.state.last_flush = -1;
                return OK;
            }
        } else if self.available() == 0 && rank(flush) <= rank(old) && flush != 4 {
            return self.error(-5);
        }
        if self.state.status == FINISH && self.available() != 0 {
            return self.error(-5);
        }
        if self.state.status < BUSY && !self.header() {
            self.state.last_flush = -1;
            return OK;
        }
        if self.available() != 0
            || self.state.encoder.lookahead != 0
            || (flush != 0 && self.state.status != FINISH)
        {
            match self.compress(flush) {
                Step::Input | Step::Full => {
                    if self.room() == 0 {
                        self.state.last_flush = -1;
                    }
                    return OK;
                }
                Step::Last => self.state.status = FINISH,
                Step::Done => {
                    let e = &mut self.state.encoder;
                    let pending = match flush {
                        1 => e.align(self.buf, 0),
                        5 => 0,
                        _ => e.stored(self.buf, 0, &[], false),
                    };
                    if flush == 3 {
                        // SAFETY: head has hash_size writable entries.
                        unsafe {
                            self.state.head.write_bytes(0, e.hash_size as usize);
                        }
                        e.slid = 0;
                        if e.lookahead == 0 {
                            e.strstart = 0;
                            e.block_start = 0;
                            e.insert = 0;
                        }
                    }
                    self.state.pending = pending as c_ulong;
                    self.drain();
                    if self.room() == 0 {
                        self.state.last_flush = -1;
                        return OK;
                    }
                }
            }
        }
        if flush != 4 {
            return OK;
        }
        if self.state.wrap <= 0 {
            return 1;
        }
        // SAFETY: Both public fields were initialized at stream reset.
        let (check, len) = unsafe { ((*self.s).adler as u32, (*self.s).total_in as u32) };
        if self.state.wrap == 2 {
            self.append(&check.to_le_bytes());
            self.append(&len.to_le_bytes());
        } else {
            self.append(&check.to_be_bytes());
        }
        self.state.wrap = -self.state.wrap;
        i32::from(self.drain())
    }
}

// SAFETY: Unique zlib.h symbol. Caller lends a live stream or null and
// the indicated readable input and writable output during the call.
#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn deflate(s: *mut Stream, flush: c_int) -> c_int {
    // SAFETY: Validate private state and cursors before constructing the
    // driver. Initialize the reachable overlay prefix before borrowing as bytes.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        if !(0..=5).contains(&flush) {
            return STREAM_ERROR;
        }
        if (*s).next_out.is_null()
            || ((*s).avail_in != 0 && (*s).next_in.is_null())
            || (state.status == FINISH && flush != 4)
        {
            (*s).msg = crate::zError(STREAM_ERROR);
            return STREAM_ERROR;
        }
        if (*s).avail_out == 0 {
            (*s).msg = crate::zError(-5);
            return -5;
        }
        // Avoid faulting in the entire allocation on short streams. Stored
        // blocks need the unflushed window plus input. Each compressed token
        // consumes at least one byte and occupies three bytes after sym_offset.
        // Fixed coding costs at most 31 bits per token, so the overlay also
        // fits the selected encoding. Reserve slack for framing and alignment.
        let capacity = state.pending_buf_size as usize;
        let old = state.initialized as usize;
        let e = &state.encoder;
        let input = ((*s).avail_in as usize).min(capacity);
        let needed = if !state.header.is_null() && state.status < BUSY {
            capacity
        } else if e.level == 0 {
            (e.strstart as usize).saturating_sub(e.block_start as usize) + input + 64
        } else {
            e.sym_offset + e.sym_next as usize + 3 * (input + e.lookahead as usize) + 64
        };
        let len = old.max(needed.min(capacity));
        if len > old {
            state.pending_buf.add(old).write_bytes(0, len - old);
            state.initialized = len as c_ulong;
        }
        let buf = slice::from_raw_parts_mut(state.pending_buf, len);
        Driver { state, buf, s }.run(flush)
    }
}
