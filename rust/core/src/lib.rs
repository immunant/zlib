//! Safe Rust implementation of zlib algorithms. See the root LICENSE.
#![forbid(unsafe_code)]
#![no_std]

pub mod adler;
pub mod crc;
pub mod deflate;
pub mod gzip;
pub mod inflate;
pub mod one_shot;
pub mod stream;
