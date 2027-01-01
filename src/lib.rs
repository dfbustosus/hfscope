#![forbid(unsafe_code)]

//! Header-only inspection of checkpoint files and bounded range sources.
//!
//! Use [`formats::inspect`] with a reader at byte zero and the length of the
//! **whole file**, not the payload length. For a public model file, use
//! [`transport::hub::inspect_public`]; both routes produce a [`formats::Report`].
//!
//! This example describes two `F32` values without supplying their bytes:
//!
//! ```
//! use hfscope::formats::inspect;
//! use std::io::Read;
//!
//! let header = br#"{"bias":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
//! let n = header.len() as u64;
//! let prefix = n.to_le_bytes();
//! let metadata = prefix.as_slice().chain(header.as_slice());
//! let report = inspect(metadata, 8 + n + 8)?;
//! assert_eq!(report.payload_bytes, 8);
//! assert_eq!(report.tensors["bias"].shape, [2]);
//! # Ok::<(), hfscope::formats::InspectError>(())
//! ```
//!
//! A valid layout says nothing about the numerical contents of those eight bytes.

pub mod formats;
pub mod transport;
