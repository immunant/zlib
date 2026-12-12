use super::*;
use std::{
    io::Read,
    os::{fd::IntoRawFd, unix::net::UnixStream},
};

#[test]
fn seek_before_first_write() {
    // Pinned C gzwrite of 19 explicit zero bytes with an eight-byte buffer,
    // optionally followed by gzputc(255). Seeking before the initial gzputc
    // or close in that revision leaves the skipped bytes uninitialized.
    let zeros = [
        31, 139, 8, 0, 0, 0, 0, 0, 0, 3, 99, 96, 192, 0, 0, 111, 201, 8, 218, 19, 0, 0, 0,
    ];
    let with_byte = [
        31, 139, 8, 0, 0, 0, 0, 0, 0, 3, 99, 96, 192, 0, 255, 1, 0, 116, 215, 34, 20, 0, 0, 0,
    ];
    for (append, expected) in [(false, zeros.as_slice()), (true, with_byte.as_slice())] {
        let (mut reader, writer) = UnixStream::pair().unwrap();
        // SAFETY: Transfer the writer to a gzip handle once, lend it
        // exclusively to each operation, then consume it with gzclose.
        unsafe {
            let file = gzdopen(writer.into_raw_fd(), c"w".as_ptr());
            assert!(!file.is_null());
            assert_eq!(gzbuffer(file.as_mut(), 8), 0);
            assert_eq!(gzseek64(file.as_mut(), 19, libc::SEEK_SET), 19);
            if append {
                assert_eq!(gzputc(file.as_mut(), 255), 255);
            }
            assert_eq!(gzclose(file), 0);
        }
        let mut actual = Vec::new();
        reader.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, expected);
    }
}
