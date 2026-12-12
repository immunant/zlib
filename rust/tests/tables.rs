//! Only linked into the private benchmark executable, never the staged library.
use zlib_core::inflate::{
    Code,
    tables::{Alphabet, Error, FIXED, build},
};

// SAFETY: Unique test symbol. tables.c passes distinct, initialized arrays
// of the declared sizes and a writable root width.
#[unsafe(no_mangle)]
pub extern "C" fn rust_table(
    kind: u32,
    lens: &[u16; 288],
    n: u32,
    bits: &mut u32,
    table: &mut [Code; 1444],
    work: &mut [u16; 288],
) -> i32 {
    let alphabet = match kind {
        0 => Alphabet::Codes,
        1 => Alphabet::Lens,
        2 => Alphabet::Dists,
        _ => {
            table[..544].copy_from_slice(&FIXED);
            return 544;
        }
    };
    match build(alphabet, &lens[..n as usize], *bits, table, work) {
        Ok((width, used)) => {
            *bits = width;
            used as i32
        }
        Err(Error::Invalid) => -1,
        Err(Error::Space) => -2,
    }
}
