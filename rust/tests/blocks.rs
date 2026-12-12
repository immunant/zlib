//! Private benchmark entry point, never linked into the staged library.
use zlib_core::deflate::Encoder;

const _: () = assert!(size_of::<Encoder>() <= 8192 && align_of::<Encoder>() <= 16);

// SAFETY: Unique symbol. blocks.c supplies aligned, disjoint, initialized
// storage, and checks the count and extent of the trailing token array.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_block(
    e: &mut Encoder,
    buf: &mut [u8; 65536],
    raw: &[u8; 16384],
    sample: *const u32,
    result: &mut [u32; 5],
) {
    // SAFETY: The two header words precede exactly count four-byte tokens.
    let (flags, tokens) = unsafe {
        (
            *sample.add(1),
            core::slice::from_raw_parts(sample.add(2).cast::<[u8; 4]>(), *sample as usize),
        )
    };
    e.sym_offset = 16384;
    e.sym_end = 16383 * 3;
    e.strategy = if flags & 2 != 0 { 4 } else { 0 };
    e.level = if flags & 32 != 0 { 0 } else { 6 };
    e.reset(true);
    if e.level != 0 {
        for &[a, b, lc, _] in tokens {
            e.tally(buf, u16::from_le_bytes([a, b]), lc);
        }
    }
    let mut kind = 2;
    let data = (flags & 16 != 0).then_some(&raw[..tokens.len()]);
    let mut n = e.flush_block(buf, 0, data, flags & 1 != 0, &mut kind);
    if flags & 4 != 0 {
        n = e.align(buf, n);
    }
    if flags & 8 != 0 {
        n = e.flush_bits(buf, n);
    }
    *result = [
        n as u32,
        e.bi_buf.into(),
        e.bi_valid as u32,
        e.bi_used as u32,
        kind as u32,
    ];
}
