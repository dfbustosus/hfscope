#![forbid(unsafe_code)]

//! Header-only inspection of checkpoint files and bounded range sources.
//!
//! Use [`inspect_file`] for a local path, [`inspect_reader`] for a reader at byte
//! zero with a known **whole-file length**, or [`transport::hub::inspect_public`]
//! for one public Hub file. Each returns the same [`Report`] alongside
//! source-specific byte counts. The lower-level [`formats::inspect`] returns
//! just the report.
//!
//! # Check a tensor before loading a model
//!
//! A layout can be valid but wrong for your application. Here the caller needs
//! a `bias` tensor containing exactly two `F32` values. The fixture supplies
//! only metadata: none of the eight bytes of weights are needed for the check.
//!
//! ```
//! use hfscope::{inspect_reader, Report};
//! use std::io::Read;
//!
//! fn accepts(report: &Report, name: &str) -> bool {
//!     matches!(report.tensors.get(name), Some(t) if t.dtype == "F32" && t.shape == [2])
//! }
//!
//! let header = br#"{"bias":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
//! let n = header.len() as u64;
//! let prefix = n.to_le_bytes();
//! let metadata = prefix.as_slice().chain(header.as_slice());
//! let inspected = inspect_reader(metadata, 8 + n + 8)?;
//! assert_eq!(inspected.bytes_read, 8 + n);
//! assert!(accepts(&inspected.report, "bias"));
//! assert!(!accepts(&inspected.report, "missing"));
//! # Ok::<(), hfscope::InspectError>(())
//! ```
//!
//! A valid layout says nothing about the numerical contents of those eight bytes.

pub mod formats;
mod local;
pub mod transport;

pub use formats::{InspectError, Report, Tensor};
pub use local::{inspect_file, inspect_reader, FileError, LocalInspection};
