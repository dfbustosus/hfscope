//! Anonymous, bounded inspection of one public Hub artifact.
//!
//! This client only implements HTTP/1.x GET. It never configures a logger,
//! looks up a Hub token, persists responses, or returns redirect locations.
//! Embedders must leave dependency-level HTTP tracing disabled: a wire logger
//! (including ureq's TRACE logging) can observe signed request targets.
//!
//! A metadata `200` may use Content-Length (at most 4 MiB) or connection close
//! (strictly less than 4 MiB, since probing EOF at the cap could over-read).
//! Artifact `206`s must have one exact range and length. Transfer codings are
//! rejected except for `chunked` alone on an HTTP/1.1 redirect without
//! Content-Length; its body is never read. Declared trailers, multipart,
//! non-identity content encodings, and informational responses are unsupported.
//! There is no fallback to a more permissive request.

mod error;
mod head_limit;
mod headers;
mod http;
mod metadata;
pub use error::diagnostic;
pub use metadata::HubFile;

use crate::{formats, transport::inspect_ranges};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use url::Url;

const HUB: &str = "https://huggingface.co";
const STORAGE: [&str; 3] = [
    "https://cas-bridge.xethub.hf.co",
    "https://cdn-lfs.hf.co",
    "https://cdn-lfs-us-1.hf.co",
];

#[derive(Debug)]
pub struct HubInspection {
    pub report: formats::Report,
    pub commit: String,
    /// Logical response-body bytes read, excluding redirect bodies and headers.
    pub metadata_bytes: u64,
    /// Bytes delivered into the format inspector's buffers, not TLS/socket traffic.
    pub artifact_bytes: u64,
    /// GETs across all origins, including redirects.
    pub requests: u64,
    /// GETs with Range, including redirects.
    pub range_requests: u64,
    pub redirects: u64,
}

/// Resolve once on the fixed HTTPS Hub origin, then read only the two pinned
/// artifact ranges. A failed inspection has no partial result or full-GET retry.
pub fn inspect_public(file: &HubFile) -> io::Result<HubInspection> {
    inspect_public_cancellable(file, &AtomicBool::new(false))
}

/// Cooperative cancellation is checked between requests, between bounded reads,
/// and after validation. An in-progress blocking call uses the remaining time
/// in the 30-second operation budget; a flag change does not interrupt a syscall
/// or preempt the synchronous JSON parser. Late results are never accepted.
pub fn inspect_public_cancellable(
    file: &HubFile,
    cancelled: &AtomicBool,
) -> io::Result<HubInspection> {
    let base = Url::parse(HUB).expect("constant Hub origin");
    let storage = STORAGE.map(|s| Url::parse(s).expect("constant storage origin"));
    inspect_at(file, &base, &storage, Duration::from_secs(30), cancelled)
}

#[derive(Clone, Copy)]
struct Budget<'a> {
    until: Instant,
    cancelled: &'a AtomicBool,
}

impl Budget<'_> {
    fn remaining(self) -> io::Result<Duration> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Hub inspection cancelled",
            ));
        }
        self.until
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "Hub inspection timed out"))
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn inspect_at(
    file: &HubFile,
    base: &Url,
    storage: &[Url],
    timeout: Duration,
    cancelled: &AtomicBool,
) -> io::Result<HubInspection> {
    let budget = Budget {
        until: Instant::now() + timeout,
        cancelled,
    };
    let mut client = http::Client::new(base, storage, budget);
    let mut ids = headers::Identity::default();
    let bytes = client.metadata(file.metadata_url(base), &mut ids)?;
    let resolved = file.resolve(&bytes)?;
    drop(bytes);
    ids.bind(&resolved)?;
    let artifact = file.artifact_url(base, &resolved);
    let result = inspect_ranges(resolved.size, |range, dst| {
        client.range(&artifact, &resolved, &mut ids, range, dst)
    });
    budget.remaining()?;
    // In particular, serde unknown-field errors can contain arbitrary text.
    let report = result.map_err(|e| match e {
        formats::InspectError::Read(e) => e, // only sanitized callback errors
        _ => invalid("invalid remote Safetensors artifact"),
    })?;
    Ok(HubInspection {
        report,
        commit: resolved.commit,
        metadata_bytes: client.counts.metadata,
        artifact_bytes: client.counts.artifact,
        requests: client.counts.requests,
        range_requests: client.counts.ranges,
        redirects: client.counts.redirects,
    })
}

#[cfg(test)]
mod tests;
