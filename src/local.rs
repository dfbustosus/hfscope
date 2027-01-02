use crate::formats::{self, InspectError, Report};
use std::error::Error;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

/// The owned result of inspecting a Safetensors header. Tensor names and error
/// messages are not sanitized for terminal output; escape them when displaying.
#[derive(Debug)]
pub struct LocalInspection {
    /// The validated layout, relative to the supplied or observed whole-file length.
    pub report: Report,
    /// Bytes delivered to the inspector by successful reads, including the prefix.
    /// This does not measure physical I/O or read-ahead by a caller's reader.
    pub bytes_read: u64,
}

/// Failure to access a local regular file or inspect its Safetensors header.
#[derive(Debug)]
pub enum FileError {
    /// Filesystem or read failure. Non-regular files yield [`io::ErrorKind::InvalidInput`].
    Io(io::Error),
    /// A parser diagnostic, including truncated input and invalid tensor layouts.
    Format(InspectError),
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "local input: {err}"),
            Self::Format(err) => err.fmt(f),
        }
    }
}

impl Error for FileError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Format(err) => Some(err),
        }
    }
}

/// Inspect a local regular file without buffering or requesting tensor values.
/// The file type is checked before opening (to reject stable FIFOs and devices)
/// and again on the open handle. The handle's length is authoritative, not a
/// snapshot guarantee if the file changes during inspection.
///
/// # Errors
/// Returns [`FileError::Io`] for filesystem errors, non-regular input, or a
/// read failure reported as [`InspectError::Read`]. All other inspection errors
/// are returned as [`FileError::Format`] with the original parser diagnostic.
pub fn inspect_file(path: impl AsRef<Path>) -> Result<LocalInspection, FileError> {
    let path = path.as_ref();
    regular_len(fs::metadata(path))?;
    let file = File::open(path).map_err(FileError::Io)?;
    let file_len = regular_len(file.metadata())?;
    inspect_reader(file, file_len).map_err(|err| match err {
        InspectError::Read(io_err) => FileError::Io(io_err),
        other => FileError::Format(other),
    })
}

fn regular_len(metadata: io::Result<fs::Metadata>) -> Result<u64, FileError> {
    let metadata = metadata.map_err(FileError::Io)?;
    if !metadata.is_file() {
        return Err(FileError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a local regular file",
        )));
    }
    Ok(metadata.len())
}

/// Inspect a reader positioned at byte zero using the length of the **whole
/// file** (prefix + JSON header + payload). Only the prefix and header are
/// requested; use an unbuffered reader if underlying read-ahead matters.
///
/// # Errors
/// Returns the original [`InspectError`] from [`formats::inspect`] on read,
/// header, or layout failure.
pub fn inspect_reader(reader: impl Read, file_len: u64) -> Result<LocalInspection, InspectError> {
    let mut counted = reader.take(file_len);
    let report = formats::inspect(&mut counted, file_len)?;
    Ok(LocalInspection {
        report,
        bytes_read: file_len - counted.limit(),
    })
}
