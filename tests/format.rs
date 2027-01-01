use hfscope::formats::inspect;
use std::io::{self, Read};

// Only these bytes may be requested. Short reads exercise read_exact's loop.
struct HeaderOnly<'a> {
    bytes: &'a [u8],
    consumed: usize,
}

impl Read for HeaderOnly<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = &self.bytes[self.consumed..];
        assert!(buf.len() <= remaining.len(), "attempted to read payload");
        let n = buf.len().min(7);
        buf[..n].copy_from_slice(&remaining[..n]);
        self.consumed += n;
        Ok(n)
    }
}

fn frame(header: &[u8]) -> Vec<u8> {
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(header);
    bytes
}

#[test]
fn inspects_three_tensors_without_requesting_any_payload() {
    let header = br#"{"z":{"dtype":"BF16","shape":[2,3],"data_offsets":[4,16]},
        "__metadata__":{"source":"synthetic"},
        "raw/name":{"dtype":"U8","shape":[10737418224],"data_offsets":[16,10737418240]},
        "a":{"dtype":"F32","shape":[],"data_offsets":[0,4]}}    "#;
    let bytes = frame(header);
    let mut reader = HeaderOnly {
        bytes: &bytes,
        consumed: 0,
    };
    let payload = 10 * (1 << 30);
    let report = inspect(&mut reader, bytes.len() as u64 + payload).unwrap();
    assert_eq!(reader.consumed, 8 + header.len());
    assert!(reader.consumed < 4096);
    assert_eq!(report.header_bytes, header.len() as u64);
    assert_eq!(report.payload_bytes, payload);
    assert_eq!(
        report
            .tensors
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["a", "raw/name", "z"]
    );
    let tensor = &report.tensors["z"];
    assert_eq!(tensor.dtype, "BF16");
    assert_eq!(tensor.shape, [2, 3]);
    assert_eq!((tensor.start, tensor.end), (4, 16));
}

fn check(header: &[u8], payload: u64) -> Result<hfscope::formats::Report, String> {
    let bytes = frame(header);
    inspect(bytes.as_slice(), bytes.len() as u64 + payload).map_err(|e| e.to_string())
}

fn invalid(header: &str, payload: u64, diagnostic: &str) {
    let err = check(header.as_bytes(), payload).unwrap_err();
    assert!(err.contains(diagnostic), "expected {diagnostic}, got {err}");
}

#[test]
fn rejects_large_or_impossible_header_after_prefix_only() {
    for (n, file_len, diagnostic) in [
        (64 * 1024 * 1024 + 1_u64, u64::MAX, "HeaderTooLarge"),
        (u64::MAX, u64::MAX, "HeaderTooLarge"),
        (42, 8 + 41, "TruncatedHeader"),
    ] {
        let bytes = n.to_le_bytes();
        let mut reader = HeaderOnly {
            bytes: &bytes,
            consumed: 0,
        };
        let err = inspect(&mut reader, file_len).unwrap_err().to_string();
        assert!(err.contains(diagnostic), "{err}");
        assert_eq!(reader.consumed, 8);
    }
}

#[test]
fn rejects_logical_and_physical_truncation() {
    for (bytes, file_len, diagnostic) in [
        (vec![], 0, "TruncatedPrefix"),
        (vec![0; 7], u64::MAX, "TruncatedPrefix"),
        (4_u64.to_le_bytes().to_vec(), 12, "TruncatedHeader"),
    ] {
        let err = inspect(bytes.as_slice(), file_len).unwrap_err().to_string();
        assert!(err.contains(diagnostic), "{err}");
    }
}

#[test]
fn scalar_and_empty_shapes_are_distinct_and_order_independent() {
    let header = br#"{"a":{"shape":[],"dtype":"F16","data_offsets":[0,2]},
        "b":{"shape":[18446744073709551615,2,0],"dtype":"F64","data_offsets":[0,0]},
        "c":{"shape":[0],"dtype":"I8","data_offsets":[2,2]},
        "d":{"shape":[0,3],"dtype":"BOOL","data_offsets":[0,0]}}"#;
    let report = check(header, 2).unwrap();
    assert_eq!(report.tensors["a"].shape, Vec::<u64>::new());
    assert_eq!(report.tensors["b"].shape, [u64::MAX, 2, 0]);
    assert!(check(br#"{"__metadata__":{"author":"nobody"}}"#, 0)
        .unwrap()
        .tensors
        .is_empty());
    invalid(
        r#"{"t":{"dtype":"U8","shape":[],"data_offsets":[0,0]}}"#,
        0,
        "SAF-001",
    );
}

fn tensor(dtype: &str, shape: &str, offsets: &str) -> String {
    format!(r#"{{"dtype":"{dtype}","shape":{shape},"data_offsets":{offsets}}}"#)
}

fn single(descriptor: &str) -> String {
    format!(r#"{{"t":{descriptor}}}"#)
}

#[test]
fn rejects_noncontiguous_and_inconsistent_ranges() {
    for (a, b, payload) in [
        ("[0,2]", "[1,3]", 3), // overlap
        ("[0,2]", "[3,5]", 5), // interior hole
        ("[1,3]", "[3,5]", 5), // initial hole
        ("[2,0]", "[2,4]", 4), // reversed
        ("[0,2]", "[2,5]", 5), // shape/width mismatch
        ("[0,2]", "[2,4]", 3), // file truncated
        ("[0,2]", "[2,4]", 5), // unindexed tail
    ] {
        let header = format!(
            r#"{{"one":{},"two":{}}}"#,
            tensor("U16", "[1]", a),
            tensor("I8", "[2]", b)
        );
        invalid(&header, payload, "SAF-001");
    }
    invalid("{}", 1, "SAF-001");
}

#[test]
fn checks_element_and_byte_count_overflow() {
    for (dtype, shape) in [
        ("U8", "[9223372036854775807,4]"),
        ("I16", "[9223372036854775808]"),
    ] {
        invalid(
            &single(&tensor(dtype, shape, "[0,0]")),
            0,
            "ByteCountOverflow",
        );
    }
    let header = single(&tensor(
        "U8",
        "[18446744073709551615]",
        "[0,18446744073709551615]",
    ));
    invalid(&header, 0, "SAF-001");
}

#[test]
fn supports_only_exact_known_dtype_names_and_widths() {
    for (dtype, width) in [
        ("BOOL", 1),
        ("I8", 1),
        ("U8", 1),
        ("F8_E4M3", 1),
        ("F8_E5M2", 1),
        ("F16", 2),
        ("BF16", 2),
        ("I16", 2),
        ("U16", 2),
        ("F32", 4),
        ("I32", 4),
        ("U32", 4),
        ("F64", 8),
        ("I64", 8),
        ("U64", 8),
    ] {
        let header = single(&tensor(dtype, "[]", &format!("[0,{width}]")));
        assert_eq!(
            check(header.as_bytes(), width).unwrap().tensors["t"].dtype,
            dtype
        );
    }
    for dtype in ["", "f32", "FP16", "I4", "Q4_0", "U8 "] {
        invalid(
            &single(&tensor(dtype, "[0]", "[0,0]")),
            0,
            "UnsupportedDtype",
        );
    }
}

#[test]
fn rejects_duplicate_and_ill_typed_json() {
    let t = tensor("U8", "[0]", "[0,0]");
    invalid(&format!(r#"{{"x":{t},"\u0078":{t}}}"#), 0, "duplicate");
    for header in [
        r#"{"__metadata__":{},"__metadata__":{}}"#,
        r#"{"__metadata__":{"k":"v","k":"v2"}}"#,
        r#"{"t":{"dtype":"U8","dtype":"I8","shape":[0],"data_offsets":[0,0]}}"#,
    ] {
        invalid(header, 0, "duplicate");
    }
    for header in [
        "",
        " []",
        " {}",
        "[]",
        "{}{}",
        "{}\0",
        "{\"t\":",
        "{\"t\":null}",
        r#"{"__metadata__":[]}"#,
        r#"{"__metadata__":{"k":123}}"#,
        r#"{"t":["U8",[0],[0,0]]}"#,
        r#"{"t":{"dtype":"U8","data_offsets":[0,0]}}"#,
        r#"{"t":{"dtype":7,"shape":[0],"data_offsets":[0,0]}}"#,
        r#"{"t":{"dtype":"U8","shape":[0],"data_offsets":[0,0],"extra":0}}"#,
    ] {
        assert!(check(header.as_bytes(), 0).is_err(), "accepted {header:?}");
    }
    for shape in ["0", "[0.0]", "[-1]", r#"["0"]"#, "[18446744073709551616]"] {
        assert!(check(single(&tensor("U8", shape, "[0,0]")).as_bytes(), 0).is_err());
    }
    for offsets in [
        "[]",
        "[0]",
        "[0,0,0]",
        "[0,-1]",
        "[0,0.5]",
        "[0,18446744073709551616]",
    ] {
        assert!(check(single(&tensor("U8", "[0]", offsets)).as_bytes(), 0).is_err());
    }
    assert!(check(b"{\"__metadata__\":{\"k\":\"\xff\"}}", 0).is_err());
}

#[test]
fn bounds_shape_rank_during_decoding() {
    let dims = |n| format!("[{}]", vec!["1"; n].join(","));
    assert!(check(single(&tensor("U8", &dims(64), "[0,1]")).as_bytes(), 1).is_ok());
    invalid(&single(&tensor("U8", &dims(65), "[0,1]")), 1, "rank");
}

#[test]
fn bounds_both_header_maps() {
    use std::fmt::Write;

    let mut header = String::from("{");
    let empty = tensor("U8", "[0]", "[0,0]");
    for i in 0..100_000 {
        write!(header, r#""{i}":{empty},"#).unwrap();
    }
    header.push_str(r#""last":{}}"#);
    invalid(&header, 0, "tensor count exceeds limit");

    header.clear();
    header.push_str(r#"{"__metadata__":{"#);
    for i in 0..16_384 {
        write!(header, r#""{i}":"v","#).unwrap();
    }
    header.push_str(r#""last":"v"}}"#);
    invalid(&header, 0, "metadata count exceeds limit");
}
