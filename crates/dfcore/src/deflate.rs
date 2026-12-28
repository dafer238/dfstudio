//! Compression of a large block of data on several cores, as one zlib
//! stream that any reader opens (attached files, PDF pages, PNG images).
//!
//! The data is compressed in bands, each ending at a byte boundary with
//! nothing carried over to the next (a full flush, RFC 1951), and the bands
//! are joined, as pigz does.

use flate2::{Compress, Compression, FlushCompress, Status};
use std::borrow::Cow;

/// Data of a band: large enough for the split to cost nothing in size.
pub const BAND: usize = 1 << 20;

/// `data` as a zlib stream (level 6).
pub fn zlib(data: &[u8]) -> Vec<u8> {
    let (first, rest) = data.split_at(data.len().min(BAND));
    let bands: Vec<&[u8]> = std::iter::once(first).chain(rest.chunks(BAND)).collect();
    zlib_bands(&bands, |b| Cow::Borrowed(b))
}

/// The zlib stream (level 6) of the data that `raw` gives for each band,
/// one after the other. `raw` runs on the thread that compresses the band.
pub fn zlib_bands<T: Sync>(bands: &[T], raw: impl Fn(&T) -> Cow<'_, [u8]> + Sync) -> Vec<u8> {
    let last = bands.len().saturating_sub(1);
    let idx: Vec<usize> = (0..bands.len()).collect();
    let packed = crate::par::map(&idx, |&i| {
        let data = raw(&bands[i]);
        (deflate(&data, i == last), adler32(&data), data.len())
    });
    // header: deflate, 32 KiB window, default level (RFC 1950)
    let mut out = Vec::with_capacity(packed.iter().map(|p| p.0.len()).sum::<usize>() + 6);
    out.extend_from_slice(&[0x78, 0x9C]);
    let mut sum = 1;
    for (z, a, n) in &packed {
        out.extend_from_slice(z);
        sum = adler32_join(sum, *a, *n);
    }
    out.extend_from_slice(&sum.to_be_bytes());
    out
}

/// Deflate data without a header, ending the stream or at a full flush.
fn deflate(data: &[u8], end: bool) -> Vec<u8> {
    let mut z = Compress::new(Compression::new(6), false);
    let mut out = Vec::with_capacity(data.len() / 4 + 1024);
    let flush = if end { FlushCompress::Finish } else { FlushCompress::Full };
    loop {
        let used = z.total_in() as usize;
        let st = z.compress_vec(&data[used..], &mut out, flush).expect("compression in memory");
        // a flush is complete once all is read and room is left over
        if st == Status::StreamEnd || (!end && z.total_in() as usize == data.len() && out.len() < out.capacity()) {
            return out;
        }
        out.reserve(out.capacity());
    }
}

/// Largest prime below 2^16, the modulus of Adler-32 (RFC 1950).
const ADLER: u32 = 65521;

/// Adler-32 checksum.
fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1, 0);
    // 5552 bytes is the most that cannot overflow
    for c in data.chunks(5552) {
        for x in c {
            a += *x as u32;
            b += a;
        }
        a %= ADLER;
        b %= ADLER;
    }
    b << 16 | a
}

/// Checksum of two pieces joined, from that of each; `n`: length of the
/// second one.
fn adler32_join(s1: u32, s2: u32, n: usize) -> u32 {
    let (a1, b1, a2, b2) = (s1 & 0xFFFF, s1 >> 16, s2 & 0xFFFF, s2 >> 16);
    let a = (a1 + a2 + ADLER - 1) % ADLER;
    let n = (n % ADLER as usize) as u64;
    let b = (b1 as u64 + b2 as u64 + n * (a1 + ADLER - 1) as u64) % ADLER as u64;
    (b as u32) << 16 | a
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Streams of every size around the bands read back with the standard
    /// decoder, which checks the Adler-32 sum; one band is what the
    /// standard encoder writes.
    #[test]
    fn reads_back() {
        let mut x = 7u32;
        let noise: Vec<u8> = (0..3 * BAND + 17)
            .map(|i| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if i / 5000 % 2 == 0 {
                    (x >> 24) as u8
                } else {
                    b'a' + (i % 7) as u8
                }
            })
            .collect();
        let ones = vec![0xFF; 2 * BAND + 1];
        for data in [&noise, &ones] {
            for n in [0, 1, 5552, 70_000, BAND, BAND + 1, 2 * BAND, data.len()] {
                let d = &data[..n];
                let z = zlib(d);
                let mut back = Vec::new();
                flate2::read::ZlibDecoder::new(&z[..]).read_to_end(&mut back).unwrap();
                assert!(back == d, "{n}");
                if n <= BAND {
                    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), Compression::new(6));
                    e.write_all(d).unwrap();
                    assert!(z == e.finish().unwrap(), "{n}");
                }
            }
        }
    }
}
