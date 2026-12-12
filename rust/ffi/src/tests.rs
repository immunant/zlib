// Compile C11 assertions against the same headers used by the test clients.
use super::stream::{GzHeader, Stream};
use std::io::Write;
use std::mem::{align_of, offset_of, size_of};
use std::process::{Command, Stdio};

#[test]
fn public_layouts() {
    let mut source =
        String::from("#define _LARGEFILE64_SOURCE 1\n#include <stddef.h>\n#include <zlib.h>\n");
    macro_rules! layout {
        ($rust:ty, $c:ident, $($field:ident),+) => {{
            let name = stringify!($c);
            source.push_str(&format!(
                "_Static_assert(sizeof({name}) == {}, \"size of {name}\");\n\
                 _Static_assert(_Alignof({name}) == {}, \"alignment of {name}\");\n",
                size_of::<$rust>(), align_of::<$rust>()
            ));
            $(
                let field = stringify!($field);
                source.push_str(&format!(
                    "_Static_assert(offsetof({name}, {field}) == {}, \"{name}.{field}\");\n",
                    offset_of!($rust, $field)
                ));
            )+
        }};
    }
    layout!(
        Stream, z_stream, next_in, avail_in, total_in, next_out, avail_out, total_out, msg, state,
        zalloc, zfree, opaque, data_type, adler, reserved
    );
    layout!(
        GzHeader, gz_header, text, time, xflags, os, extra, extra_len, extra_max, name, name_max,
        comment, comm_max, hcrc, done
    );
    source.push_str("typedef struct gzFile_s gzFile_s;\n");
    layout!(zlib_core::gzip::Cursor, gzFile_s, have, next, pos);
    let reference =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build/reference/current");
    assert!(
        reference.join("zlib.h").exists(),
        "run sh bench/reference.sh first"
    );
    let mut compiler = Command::new("cc")
        .arg("-I")
        .arg(reference)
        .args(["-std=c11", "-fsyntax-only", "-x", "c", "-"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    compiler
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    assert!(compiler.wait().unwrap().success());
}

#[test]
fn block_encoding_in_c_allocated_state() {
    use zlib_core::deflate::{Config, Encoder};
    // SAFETY: Simulate the zero-filled encoder used by deflateInit2_.
    // All fields of this repr(C) structure contain only integer values.
    let mut e: Encoder = unsafe { std::mem::zeroed() };
    e.configure(&Config::new(6, 8, -15, 8, 0).unwrap());
    e.reset(false);
    let mut buf = [0; 65536];
    let mut kind = 2;
    assert_eq!(e.flush_block(&mut buf, 0, None, true, &mut kind), 2);
    assert_eq!(&buf[..2], &[3, 0]);
    assert_eq!(kind, 0);
    kind = 2;
    // Regression: internal node indices exceed nine bits for a full alphabet.
    let mut raw = [0; 4096];
    for (i, byte) in raw.iter_mut().enumerate() {
        *byte = i as u8;
        e.tally(&mut buf, 0, *byte);
    }
    assert_eq!(
        e.flush_block(&mut buf, 0, Some(&raw), false, &mut kind),
        4101
    );
    assert_eq!(kind, 0);
    assert_eq!(&buf[..5], &[0, 0, 16, 255, 239]);
    assert_eq!(&buf[5..4101], &raw);
    e.tally(&mut buf, 0, b'a');
    e.tally(&mut buf, 1, 255);
    kind = 2;
    assert_eq!(e.flush_block(&mut buf, 0, None, true, &mut kind), 4);
    assert_eq!(kind, 1);
    assert_eq!(&buf[..4], &[0x4b, 0x1c, 0x05, 0]);
    // Exercise overlong trees, repeats and byte alignment across blocks.
    let (mut a, mut b) = (1, 2);
    for i in 0..18 {
        for _ in 0..a {
            e.tally(&mut buf, 0, i);
        }
        (a, b) = (b, a + b);
    }
    e.flush_block(&mut buf, 0, None, true, &mut kind);
    assert_eq!(buf[0] & 7, 5);
    for i in 0..256 {
        e.tally(&mut buf, 1 + i * 124, i as u8);
    }
    let n = e.flush_block(&mut buf, 0, None, false, &mut kind);
    assert_eq!(buf[0] & 7, 4);
    let n = e.flush_bits(&mut buf, n);
    assert!(e.bi_valid < 8);
    let end = e.align(&mut buf, n);
    assert!(end > n && e.bi_valid < 8);
    let header = 4 + (e.bi_valid as usize + 3).div_ceil(8);
    e.level = 0;
    assert_eq!(
        e.flush_block(&mut buf, 0, Some(&[]), true, &mut kind),
        header
    );
    assert_eq!(e.bi_used, 8);
}
