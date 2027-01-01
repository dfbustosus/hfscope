//! Safetensors header inspection; tensor offsets are relative to the payload.

use serde::de::{self, value::MapAccessDeserializer, Error as _, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use std::{fmt, io, io::Read};

const MAX_HEADER_BYTES: u64 = 64 << 20;
const MAX_TENSORS: usize = 100_000;
const MAX_METADATA_PAIRS: usize = 16_384;
const MAX_RANK: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Length declared by the prefix (including any JSON padding, not the prefix).
    pub header_bytes: u64,
    /// Indexed byte count, checked against the supplied file length, never read.
    pub payload_bytes: u64,
    pub tensors: BTreeMap<String, Tensor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tensor {
    pub dtype: String,
    pub shape: Vec<u64>,
    /// Inclusive start and exclusive end, relative to the first payload byte.
    pub start: u64,
    pub end: u64,
}

#[derive(Debug)]
#[non_exhaustive]
pub enum InspectError {
    TruncatedPrefix,
    HeaderTooLarge,
    TruncatedHeader,
    InvalidHeaderStart,
    Read(io::Error),
    HeaderJson(serde_json::Error),
    UnsupportedDtype,
    ByteCountOverflow,
    Layout(&'static str),
}

impl fmt::Display for InspectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TruncatedPrefix => f.write_str("TruncatedPrefix: need 8 bytes"),
            Self::HeaderTooLarge => write!(f, "HeaderTooLarge: limit is {MAX_HEADER_BYTES} bytes"),
            Self::TruncatedHeader => f.write_str("TruncatedHeader: incomplete declared header"),
            Self::InvalidHeaderStart => f.write_str("InvalidHeaderStart: expected '{' at byte 8"),
            Self::Read(err) => write!(f, "error reading Safetensors header: {err}"),
            Self::HeaderJson(err) => write!(f, "invalid Safetensors header: {err}"),
            Self::UnsupportedDtype => {
                f.write_str("UnsupportedDtype: unknown or unsupported storage dtype")
            }
            Self::ByteCountOverflow => f.write_str("ByteCountOverflow: tensor size exceeds u64"),
            Self::Layout(reason) => write!(f, "SAF-001: {reason}"),
        }
    }
}

impl std::error::Error for InspectError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read(err) => Some(err),
            Self::HeaderJson(err) => Some(err),
            _ => None,
        }
    }
}

/// Read the 8-byte prefix and exactly the declared JSON header on success.
/// Supply the length of the entire file, including prefix and payload. Use an
/// unbuffered `File` positioned at byte zero to avoid caller-side read-ahead.
pub fn inspect(mut reader: impl Read, file_len: u64) -> Result<Report, InspectError> {
    inspect_with(file_len, |_, buf| reader.read_exact(buf))
}

/// Request the prefix and then the validated, nonempty header at absolute file offsets.
pub(crate) fn inspect_with(
    file_len: u64,
    mut read_exact_at: impl FnMut(u64, &mut [u8]) -> io::Result<()>,
) -> Result<Report, InspectError> {
    let after_prefix = file_len
        .checked_sub(8)
        .ok_or(InspectError::TruncatedPrefix)?;
    let mut prefix = [0; 8];
    read_exact_at(0, &mut prefix).map_err(|err| read_error(err, InspectError::TruncatedPrefix))?;
    let header_bytes = u64::from_le_bytes(prefix);
    if header_bytes == 0 {
        return Err(InspectError::InvalidHeaderStart);
    }
    if header_bytes > MAX_HEADER_BYTES {
        return Err(InspectError::HeaderTooLarge);
    }
    let payload_bytes = after_prefix
        .checked_sub(header_bytes)
        .ok_or(InspectError::TruncatedHeader)?;

    let tensors = {
        let n = usize::try_from(header_bytes).map_err(|_| InspectError::HeaderTooLarge)?;
        let mut header = vec![0; n];
        read_exact_at(8, &mut header)
            .map_err(|err| read_error(err, InspectError::TruncatedHeader))?;
        if header.first() != Some(&b'{') {
            return Err(InspectError::InvalidHeaderStart);
        }
        let mut json = serde_json::Deserializer::from_slice(&header);
        let tensors = json
            .deserialize_map(HeaderVisitor)
            .map_err(InspectError::HeaderJson)?;
        json.end().map_err(InspectError::HeaderJson)?;
        tensors
    };
    validate_layout(&tensors, payload_bytes)?;
    Ok(Report {
        header_bytes,
        payload_bytes,
        tensors,
    })
}

fn read_error(err: io::Error, short: InspectError) -> InspectError {
    if err.kind() == io::ErrorKind::UnexpectedEof {
        short
    } else {
        InspectError::Read(err)
    }
}

struct HeaderVisitor;

impl<'de> Visitor<'de> for HeaderVisitor {
    type Value = BTreeMap<String, Tensor>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a map of tensor names to descriptors")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut tensors = BTreeMap::new();
        let mut has_metadata = false;
        while let Some(key) = map.next_key::<String>()? {
            if key == "__metadata__" {
                if has_metadata {
                    return Err(A::Error::duplicate_field("__metadata__"));
                }
                has_metadata = true;
                map.next_value::<Metadata>()?;
                continue;
            }
            if tensors.len() >= MAX_TENSORS {
                return Err(A::Error::custom("tensor count exceeds limit"));
            }
            match tensors.entry(key) {
                Entry::Occupied(_) => return Err(A::Error::custom("duplicate tensor name")),
                Entry::Vacant(entry) => {
                    entry.insert(map.next_value()?);
                }
            }
        }
        Ok(tensors)
    }
}

// Metadata isn't part of Report, but is still required to be string-to-string.
struct Metadata;

impl<'de> Deserialize<'de> for Metadata {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_map(Metadata)
    }
}

impl<'de> Visitor<'de> for Metadata {
    type Value = Metadata;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a string-to-string metadata object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut keys = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if keys.len() >= MAX_METADATA_PAIRS {
                return Err(A::Error::custom("metadata count exceeds limit"));
            }
            if !keys.insert(key) {
                return Err(A::Error::custom("duplicate metadata key"));
            }
            map.next_value::<String>()?;
        }
        Ok(Metadata)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Descriptor {
    dtype: String,
    #[serde(deserialize_with = "shape")]
    shape: Vec<u64>,
    data_offsets: [u64; 2],
}

impl<'de> Deserialize<'de> for Tensor {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Serde's derived struct visitor would also accept positional arrays.
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = Tensor;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a tensor descriptor object")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Tensor, A::Error> {
                let Descriptor {
                    dtype,
                    shape,
                    data_offsets: [start, end],
                } = Descriptor::deserialize(MapAccessDeserializer::new(map))?;
                Ok(Tensor {
                    dtype,
                    shape,
                    start,
                    end,
                })
            }
        }
        d.deserialize_map(Object)
    }
}

fn shape<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u64>, D::Error> {
    struct Dims;
    impl<'de> Visitor<'de> for Dims {
        type Value = Vec<u64>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an array of unsigned dimensions")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut dims = Vec::new();
            while let Some(dim) = seq.next_element()? {
                if dims.len() == MAX_RANK {
                    return Err(de::Error::custom("tensor rank exceeds limit"));
                }
                dims.push(dim);
            }
            Ok(dims)
        }
    }
    d.deserialize_seq(Dims)
}

fn expected_bytes(t: &Tensor) -> Result<u64, InspectError> {
    let width = match t.dtype.as_str() {
        "BOOL" | "I8" | "U8" | "F8_E4M3" | "F8_E5M2" => 1_u64,
        "F16" | "BF16" | "I16" | "U16" => 2,
        "F32" | "I32" | "U32" => 4,
        "F64" | "I64" | "U64" => 8,
        _ => return Err(InspectError::UnsupportedDtype),
    };
    // A zero dimension anywhere makes the product zero, even if an earlier
    // partial product would overflow. The empty product (scalar) is one.
    if t.shape.contains(&0) {
        return Ok(0);
    }
    t.shape
        .iter()
        .try_fold(width, |n, &dim| n.checked_mul(dim))
        .ok_or(InspectError::ByteCountOverflow)
}

fn validate_layout(
    tensors: &BTreeMap<String, Tensor>,
    payload_bytes: u64,
) -> Result<(), InspectError> {
    let mut ranges = Vec::with_capacity(tensors.len());
    for t in tensors.values() {
        let n = expected_bytes(t)?;
        if t.end.checked_sub(t.start) != Some(n) {
            return Err(InspectError::Layout(
                "range length disagrees with tensor size",
            ));
        }
        ranges.push((t.start, t.end));
    }
    // Tie-break on end, so empty tensors sort first at each boundary.
    ranges.sort_unstable();
    let mut cursor = 0;
    for (start, end) in ranges {
        if start != cursor {
            return Err(InspectError::Layout(
                "hole or overlap between tensor ranges",
            ));
        }
        cursor = end;
    }
    if cursor != payload_bytes {
        return Err(InspectError::Layout(
            "indexed payload length differs from file length",
        ));
    }
    Ok(())
}
