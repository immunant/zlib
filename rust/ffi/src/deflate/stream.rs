//! Raw access for the safe streaming driver.
use super::*;
use core::slice;

// Constructed only after validating both caller ranges. Driver advances
// by the number of bytes just read or written and never retains a slice.
struct Cursors {
    src: *const u8,
    header: *mut GzHeader,
    dst: *mut u8,
}

impl Buffers for Cursors {
    fn string_byte(&self, comment: bool, index: usize) -> u8 {
        // SAFETY: The driver requests bytes through the first NUL only
        // for a present string in the registered, live gzip header.
        unsafe {
            let p = if comment {
                (*self.header).comment
            } else {
                (*self.header).name
            };
            *p.wrapping_add(index)
        }
    }

    fn input(&self, n: usize) -> &[u8] {
        if n == 0 {
            return &[];
        }
        // SAFETY: The driver bounds n by available input and isize::MAX.
        unsafe { slice::from_raw_parts(self.src, n) }
    }
    fn suffix(&self, n: usize) -> &[u8] {
        // SAFETY: Stored blocks retain at most the last window of consumed input.
        unsafe { slice::from_raw_parts(self.src.sub(n), n) }
    }
    fn advance(&mut self, n: usize, copy: bool) {
        // SAFETY: n bytes were just read. Direct blocks reserve the same
        // output space and allow overlapping input and output.
        unsafe {
            if copy {
                ptr::copy(self.src, self.dst, n);
                self.dst = self.dst.add(n);
            }
            self.src = self.src.add(n);
        }
    }
    fn write(&mut self, data: &[u8]) {
        // SAFETY: Private storage is disjoint from the reserved caller range.
        unsafe {
            ptr::copy_nonoverlapping(data.as_ptr(), self.dst, data.len());
            self.dst = self.dst.add(data.len());
        }
    }
}

// SAFETY: The caller keeps registered fields and terminated strings
// readable and disjoint from the encoder's working storage.
unsafe fn header<'a>(h: *mut GzHeader) -> Option<Header<'a>> {
    if h.is_null() {
        return None;
    }
    // SAFETY: Only present fields are read. The wire length uses 16 bits.
    unsafe {
        Some(Header {
            text: (*h).text != 0,
            hcrc: (*h).hcrc != 0,
            time: (*h).time as u32,
            os: (*h).os as u8,
            extra: (!(*h).extra.is_null())
                .then(|| slice::from_raw_parts((*h).extra, (*h).extra_len as u16 as usize)),
            name: !(*h).name.is_null(),
            comment: !(*h).comment.is_null(),
        })
    }
}

// SAFETY: Unique zlib.h symbol. Caller lends a live stream or null and
// the indicated readable input and writable output during the call.
#[unsafe(no_mangle)]
unsafe extern "C" fn deflate(s: *mut Stream, flush: c_int) -> c_int {
    // SAFETY: Forward the validated ABI arguments and their original ranges.
    unsafe { step(s, flush) }
}

// SAFETY: Requires the same stream and storage contract as deflate.
pub(crate) unsafe fn step(s: *mut Stream, flush: c_int) -> c_int {
    // SAFETY: Validate private state and cursors before constructing the
    // driver. Initialize the reachable overlay prefix before borrowing as bytes.
    unsafe {
        let Some(state) = checked(s) else {
            return STREAM_ERROR;
        };
        if let Err((rc, publish)) = validate(state.control.status, flush, || {
            let valid = !(*s).next_out.is_null() && ((*s).avail_in == 0 || !(*s).next_in.is_null());
            (valid, (*s).avail_out)
        }) {
            if publish {
                (*s).msg = message(rc).as_ptr();
            }
            return rc;
        }
        let needed = state.encoder.overlay(
            state.control.pending_buf_size as usize,
            (*s).avail_in,
            !state.header.is_null(),
            state.control.status,
        );
        let len = extend_overlay(state, needed);
        let buf = slice::from_raw_parts_mut(state.pending_buf, len);

        let mut driver = Driver {
            storage: history::Regions::new(state),
            encoder: &mut state.encoder,
            buf,
            io: Cursors {
                src: (*s).next_in,
                header: state.header,
                dst: (*s).next_out,
            },
            control: &mut state.control,
            check: (*s).adler,
            total_in: (*s).total_in,
            data_type: (*s).data_type,
            room: (*s).avail_out,
            available: (*s).avail_in,
        };
        let rc = driver.run(flush, || header(state.header));
        (*s).adler = driver.check;
        (*s).total_in = driver.total_in;
        (*s).total_out = (*s)
            .total_out
            .wrapping_add(((*s).avail_out - driver.room) as c_ulong);
        (*s).data_type = driver.data_type;
        (*s).avail_out = driver.room;
        (*s).avail_in = driver.available;
        (*s).next_in = driver.io.src;
        (*s).next_out = driver.io.dst;
        if rc < 0 {
            (*s).msg = message(rc).as_ptr();
        }
        rc
    }
}
