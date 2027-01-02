mod support;

use hfscope::{inspect_file, inspect_reader, FileError, InspectError, LocalInspection};
use std::error::Error;
use std::fs;
use std::io::{self, Read};
use support::FixtureDir;

struct ShortReader<'a> {
    metadata: &'a [u8],
    delivered: usize,
}

impl Read for ShortReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = &self.metadata[self.delivered..];
        assert!(buf.len() <= remaining.len(), "read requested payload");
        let n = buf.len().min(3);
        buf[..n].copy_from_slice(&remaining[..n]);
        self.delivered += n;
        Ok(n)
    }
}

#[test]
fn regular_file_and_short_reader_agree_without_requesting_payload() {
    let dir = FixtureDir::new();
    let header = br#"{"x\n":{"dtype":"U8","shape":[4],"data_offsets":[0,4]}}  "#;
    let path = dir.framed("fixture.safetensors", header, &[1, 2, 3, 4]);
    let bytes = fs::read(&path).unwrap();

    let metadata = &bytes[..8 + header.len()];
    let mut reader = ShortReader {
        metadata,
        delivered: 0,
    };
    let memory = inspect_reader(&mut reader, bytes.len() as u64).unwrap();
    let LocalInspection { report, bytes_read } = inspect_file(path).unwrap();
    assert_eq!(report, memory.report);
    assert_eq!(report.tensors["x\n"].shape, [4]);
    assert_eq!(report.payload_bytes, 4);
    assert_eq!(reader.delivered, metadata.len());
    assert_eq!(memory.bytes_read, reader.delivered as u64);
    assert_eq!(bytes_read, memory.bytes_read);
}

#[test]
fn header_read_timeout_is_distinct_from_early_eof() {
    struct TimedOut;
    impl Read for TimedOut {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::TimedOut.into())
        }
    }

    let header_len = 2_u64;
    let prefix = header_len.to_le_bytes();
    let file_len = 8 + header_len;
    let timed_out = prefix.as_slice().chain(TimedOut);
    assert!(matches!(
        inspect_reader(timed_out, file_len),
        Err(InspectError::Read(e)) if e.kind() == io::ErrorKind::TimedOut
    ));
    assert!(matches!(
        inspect_reader(prefix.as_slice(), file_len),
        Err(InspectError::TruncatedHeader)
    ));
}

#[test]
fn missing_path_and_directory_are_input_io_errors() {
    let dir = FixtureDir::new();
    for (path, kind, text) in [
        (dir.path().join("absent"), io::ErrorKind::NotFound, "input"),
        (
            dir.path().to_owned(),
            io::ErrorKind::InvalidInput,
            "regular file",
        ),
    ] {
        let err = inspect_file(path).unwrap_err();
        assert!(matches!(&err, FileError::Io(e) if e.kind() == kind));
        assert!(err.source().unwrap().is::<io::Error>());
        assert!(err.to_string().contains(text));
    }
}

#[test]
fn malformed_files_preserve_parser_errors_and_diagnostics() {
    let dir = FixtureDir::new();
    for (path, text) in [
        (
            dir.framed("bad.safetensors", b"{", &[]),
            "invalid Safetensors header",
        ),
        (dir.framed("trailing.safetensors", b"{}", &[1]), "SAF-001"),
    ] {
        let bytes = fs::read(&path).unwrap();
        let reader_err = inspect_reader(bytes.as_slice(), bytes.len() as u64).unwrap_err();
        let err = inspect_file(&path).unwrap_err();
        assert!(matches!(err, FileError::Format(_)));
        assert!(err.source().unwrap().is::<InspectError>());
        assert_eq!(err.to_string(), reader_err.to_string());
        assert!(err.to_string().contains(text));
    }
}
