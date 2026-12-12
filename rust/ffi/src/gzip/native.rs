//! Native descriptor, memory and codec access for one file operation.
use super::*;
use crate::{deflate, inflate};
use zlib_core::one_shot::Available;

// The caller range is lent only during File::call. The embedded stream
// never moves while live. Both buffers are exclusive malloc allocations.
pub(super) struct Native<'a> {
    pub(super) data: &'a mut Resources,
    pub(super) caller: *mut u8,
}

impl Native<'_> {
    fn address(&self, p: Address) -> *mut u8 {
        match p.region {
            Region::Input => self.data.input,
            Region::Output => self.data.output,
            Region::Caller => self.caller,
        }
        .wrapping_add(p.offset)
    }
}

impl Device for Native<'_> {
    fn seek(&mut self, offset: i64, origin: Origin) -> i64 {
        let whence = match origin {
            Origin::Start => libc::SEEK_SET,
            Origin::Current => libc::SEEK_CUR,
            Origin::End => libc::SEEK_END,
        };
        seek(self.data.fd, offset, whence)
    }

    fn read(&mut self, to: Address, n: u32) -> Result<u32, Failure> {
        // SAFETY: Core reserves n writable bytes at to and caps syscall lengths
        // at 1 GiB. errno is private to this thread.
        let got = unsafe {
            *errno_slot() = 0;
            libc::read(self.data.fd, self.address(to).cast(), n as _)
        };
        u32::try_from(got).map_err(|_| self.failure())
    }

    fn write(&mut self, from: Address, n: u32) -> Result<u32, Failure> {
        // SAFETY: The selected range contains n initialized bytes belonging
        // to the caller or to the live handle. The count fits the CRT type.
        let sent = unsafe {
            *errno_slot() = 0;
            libc::write(self.data.fd, self.address(from).cast(), n as _)
        };
        u32::try_from(sent).map_err(|_| self.failure())
    }

    fn failure(&self) -> Failure {
        // SAFETY: Read this thread's error slot before another CRT call.
        let code = unsafe { *errno_slot() };
        if code == libc::EAGAIN || code == libc::EWOULDBLOCK {
            Failure::Again
        } else {
            Failure::Other
        }
    }

    fn close(&mut self) -> bool {
        // SAFETY: Closing consumes the descriptor and owned copy of the path.
        unsafe {
            libc::free(self.data.path.cast());
            libc::close(self.data.fd) == 0
        }
    }
}

impl Resources {
    fn slot(&mut self, region: Region) -> &mut *mut u8 {
        match region {
            Region::Input => &mut self.input,
            Region::Output => &mut self.output,
            Region::Caller => unreachable!(),
        }
    }
}

impl Memory for Native<'_> {
    fn allocate(&mut self, region: Region, n: usize) -> bool {
        let slot = self.data.slot(region);
        // SAFETY: Core requests an empty private slot, with size checked by gzbuffer.
        *slot = unsafe { libc::malloc(n) }.cast();
        !slot.is_null()
    }
    fn grow(&mut self, n: usize) -> bool {
        // SAFETY: No borrowed input remains in the private allocation.
        // A failed realloc leaves the original allocation owned by the file.
        let grown: *mut u8 = unsafe { libc::realloc(self.data.input.cast(), n) }.cast();
        if grown.is_null() {
            return false;
        }
        self.data.input = grown;
        true
    }
    fn free(&mut self, region: Region) {
        let slot = self.data.slot(region);
        // SAFETY: Only private malloc slots can be released. Detach on release.
        unsafe {
            libc::free((*slot).cast());
        }
        *slot = ptr::null_mut();
    }
    fn copy(&mut self, from: Address, to: Address, n: usize) {
        // SAFETY: The driver bounds both ranges and copies only initialized
        // bytes. Compaction and pushback permit overlap.
        unsafe {
            ptr::copy(self.address(from), self.address(to), n);
        }
    }
    fn bytes(&self, from: Address, n: usize) -> &[u8] {
        // SAFETY: Core inspects only initialized input, buffered output or
        // the single byte produced by get. The slice ends before mutation.
        unsafe { core::slice::from_raw_parts(self.address(from), n) }
    }
    fn put(&mut self, to: Address, byte: u8) {
        // SAFETY: Core reserved one byte for a terminator or pushback.
        unsafe {
            *self.address(to) = byte;
        }
    }
    fn zero(&mut self, n: usize) {
        // SAFETY: The gap prefix is bounded by the private input capacity.
        unsafe {
            self.data.input.write_bytes(0, n);
        }
    }
    fn clear_message(&mut self) {
        if !self.data.msg.is_null() {
            // SAFETY: Non-null messages are uniquely owned malloc strings.
            unsafe {
                libc::free(self.data.msg.cast());
            }
            self.data.msg = ptr::null_mut();
        }
    }
    fn message(&mut self, text: Message) -> bool {
        // SAFETY: Path is a live owned string. Copy the CRT diagnostic
        // before the next strerror call and retain its NUL terminator.
        unsafe {
            let text = match text {
                Message::Text(text) => text,
                Message::System => {
                    let p = libc::strerror(*errno_slot());
                    if p.is_null() {
                        c"stdio error (consult errno)"
                    } else {
                        CStr::from_ptr(p)
                    }
                }
            };
            let path = CStr::from_ptr(self.data.path).to_bytes();
            let msg = text.to_bytes_with_nul();
            let Some(size) = path
                .len()
                .checked_add(msg.len() + 2)
                .filter(|&n| n <= isize::MAX as usize)
            else {
                return false;
            };
            let p = libc::malloc(size).cast::<u8>();
            if p.is_null() {
                return false;
            }
            ptr::copy_nonoverlapping(path.as_ptr(), p, path.len());
            ptr::copy_nonoverlapping(b": ".as_ptr(), p.add(path.len()), 2);
            ptr::copy_nonoverlapping(msg.as_ptr(), p.add(path.len() + 2), msg.len());
            self.data.msg = p.cast();
        }
        true
    }
}

impl Codecs for Native<'_> {
    fn start(&mut self, codec: Codec) -> bool {
        // SAFETY: The embedded stream has initialized allocator fields and
        // its final address. Only core initialization attaches a codec.
        let s = &raw mut self.data.stream;
        let rc = unsafe {
            match codec {
                Codec::Encode {
                    level,
                    bits,
                    strategy,
                } => deflate::start(s, level, 8, bits, 8, strategy),
                Codec::Decode { bits } => inflate::start(s, bits),
            }
        };
        rc == OK
    }
    fn reset(&mut self, mode: Mode) {
        // SAFETY: Core selects the live codec at the start of a member.
        let s = &raw mut self.data.stream;
        unsafe {
            match mode {
                Mode::Read => inflate::restart(s),
                Mode::Write => deflate::restart(s),
            };
        }
    }
    fn end(&mut self, mode: Mode) {
        // SAFETY: Close transfers the initialized codec once to its allocator.
        let s = &raw mut self.data.stream;
        unsafe {
            match mode {
                Mode::Read => inflate::end(s),
                Mode::Write => deflate::end(s),
            };
        }
    }
    fn step(
        &mut self,
        mode: Mode,
        input: Address,
        output: Address,
        available: &mut Available,
        flush: i32,
    ) -> i32 {
        self.data.stream.next_in = self.address(input);
        self.data.stream.next_out = self.address(output);
        self.data.stream.avail_in = available.input;
        self.data.stream.avail_out = available.output;
        let s = &raw mut self.data.stream;
        // SAFETY: Driver supplies disjoint readable and writable ranges
        // for the selected codec. They remain lent for this call.
        let rc = unsafe {
            match mode {
                Mode::Read => inflate::step(s, flush),
                Mode::Write => deflate::step(s, flush),
            }
        };
        available.input = self.data.stream.avail_in;
        available.output = self.data.stream.avail_out;
        rc
    }
    fn params(&mut self, level: i32, strategy: i32, output: Address, room: &mut u32) {
        self.data.stream.next_in = ptr::null();
        self.data.stream.avail_in = 0;
        self.data.stream.next_out = self.address(output);
        self.data.stream.avail_out = *room;
        // SAFETY: The driver drained input and supplies the remaining
        // private output space for a possible block flush.
        unsafe {
            deflate::params(&raw mut self.data.stream, level, strategy);
        }
        *room = self.data.stream.avail_out;
    }
    fn diagnostic(&self) -> Option<&'static CStr> {
        let msg = self.data.stream.msg;
        // SAFETY: The decoder publishes only static, terminated messages.
        (!msg.is_null()).then(|| unsafe { CStr::from_ptr(msg) })
    }
}
