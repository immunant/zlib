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
