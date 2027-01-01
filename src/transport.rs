//! Exact-range inspection and a bounded, anonymous Hugging Face Hub source.

pub mod hub;

use crate::formats::{inspect_with, InspectError, Report};
use std::{cmp::Ordering, io, ops::RangeInclusive};

/// Inspect the prefix and header of one immutable artifact. `file_len` is its
/// total length in bytes; every call to `read_range` must address that same artifact.
///
/// Each call requests one absolute byte interval, both endpoints inclusive.
/// The callback writes into a borrowed buffer exactly as long as the interval
/// and returns the actual body byte count, not the number that fit. A short or
/// oversized reply, cancellation reported as an I/O error, or any other I/O
/// error stops inspection without another request.
///
/// The caller owns the source and all I/O. An HTTP source must validate status,
/// range and framing itself; it should reject excess data rather than drain it
/// to compute a count.
pub fn inspect_ranges(
    file_len: u64,
    mut read_range: impl FnMut(RangeInclusive<u64>, &mut [u8]) -> io::Result<usize>,
) -> Result<Report, InspectError> {
    inspect_with(file_len, |start, buf| {
        let len = u64::try_from(buf.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        let end = len
            .checked_sub(1)
            .and_then(|delta| start.checked_add(delta))
            .ok_or(io::ErrorKind::InvalidInput)?;
        match read_range(start..=end, buf)?.cmp(&buf.len()) {
            Ordering::Equal => Ok(()),
            Ordering::Less => Err(io::ErrorKind::UnexpectedEof.into()),
            Ordering::Greater => Err(io::ErrorKind::InvalidData.into()),
        }
    })
}
