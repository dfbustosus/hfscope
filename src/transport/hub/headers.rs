//! Header validation only. No function in this module can consume a body.

use super::{
    invalid,
    metadata::{Resolved, MAX_METADATA},
};
use std::{collections::HashMap, io};
use ureq::http::HeaderMap;
use url::Origin;

pub(super) fn one<'a>(h: &'a HeaderMap, name: &str) -> io::Result<Option<&'a str>> {
    let mut values = h.get_all(name).iter();
    let value = values
        .next()
        .map(|v| v.to_str())
        .transpose()
        .map_err(|_| invalid("invalid response field"))?;
    if values.next().is_some() {
        return Err(invalid("duplicate response field"));
    }
    Ok(value)
}

fn number(h: &HeaderMap, name: &str) -> io::Result<Option<u64>> {
    one(h, name)?
        .map(|v| {
            if !v.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid("invalid response length"));
            }
            v.parse().map_err(|_| invalid("invalid response length"))
        })
        .transpose()
}

pub(super) fn framing(h: &HeaderMap, allow_chunked_redirect: bool) -> io::Result<Option<u64>> {
    let len = number(h, "content-length")?;
    if one(h, "content-encoding")?.is_some_and(|v| !v.eq_ignore_ascii_case("identity")) {
        return Err(invalid("encoded response not supported"));
    }
    // No transfer coding on a consumed response. A supported redirect can
    // declare chunked alone: its connection is dropped without a body reader.
    if h.contains_key("trailer")
        || one(h, "transfer-encoding")?.is_some_and(|coding| {
            !allow_chunked_redirect || len.is_some() || !coding.eq_ignore_ascii_case("chunked")
        })
    {
        return Err(invalid("unsupported response framing"));
    }
    if let Some(v) = one(h, "content-type")? {
        let mime = v
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if mime.starts_with("multipart/") || v.contains(',') {
            return Err(invalid("multipart or ambiguous response type"));
        }
    }
    Ok(len)
}

fn agree<T: PartialEq>(slot: &mut Option<T>, value: T) -> io::Result<()> {
    if let Some(prior) = slot {
        if *prior != value {
            return Err(invalid("conflicting response identity"));
        }
    } else {
        *slot = Some(value);
    }
    Ok(())
}

fn tag(h: &HeaderMap, name: &str, allow_weak: bool) -> io::Result<Option<String>> {
    one(h, name)?
        .map(|value| {
            // Require one ASCII entity-tag. Do not split opaque tags on commas,
            // case-fold, strip quotation marks for comparison, or interpret as a hash.
            let quoted = if allow_weak {
                value.strip_prefix("W/").unwrap_or(value)
            } else {
                value
            };
            let opaque = quoted.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
            if !opaque.is_some_and(|v| v.bytes().all(|b| b == b'!' || (b'#'..=b'~').contains(&b))) {
                return Err(invalid("unsupported response validator"));
            }
            Ok(value.to_owned())
        })
        .transpose()
}

#[derive(Default)]
pub(super) struct Identity {
    commit: Option<String>,
    api: ObjectIdentity,
    artifact: ObjectIdentity,
}

#[derive(Default)]
struct ObjectIdentity {
    size: Option<u64>,
    linked: Option<String>,
    // A storage origin need not use the Hub's validator namespace.
    origins: HashMap<Origin, OriginTags>,
}

#[derive(Default)]
struct OriginTags {
    linked_here: bool,
    representation: Option<String>,
}

impl Identity {
    pub(super) fn observe(
        &mut self,
        h: &HeaderMap,
        metadata: bool,
        origin: Origin,
        redirect: bool,
    ) -> io::Result<()> {
        if let Some(v) = one(h, "x-repo-commit")? {
            if !matches!(v.len(), 40 | 64) || !v.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid("invalid response commit"));
            }
            agree(&mut self.commit, v.to_ascii_lowercase())?;
        }
        let object = if metadata {
            &mut self.api
        } else {
            &mut self.artifact
        };
        if let Some(n) = number(h, "x-linked-size")? {
            if metadata && n > MAX_METADATA as u64 {
                return Err(invalid("Hub metadata exceeds byte limit"));
            }
            agree(&mut object.size, n)?;
        }
        let here = object.origins.entry(origin).or_default();
        if let Some(v) = tag(h, "x-linked-etag", metadata)? {
            agree(&mut object.linked, v)?;
            here.linked_here = true;
        }
        // Validate every ETag, but only a final response describes the bytes
        // we're inspecting. A fresh signed redirect may have a fresh ETag.
        let etag = tag(h, "etag", metadata || redirect)?;
        if let Some(v) = etag.filter(|_| !redirect) {
            agree(&mut here.representation, v)?;
        }
        if here.linked_here && here.representation.is_some() && here.representation != object.linked
        {
            return Err(invalid("conflicting linked and representation validators"));
        }
        Ok(())
    }

    pub(super) fn bind_metadata_size(&mut self, n: u64) -> io::Result<()> {
        agree(&mut self.api.size, n)
    }

    pub(super) fn bind(&mut self, r: &Resolved) -> io::Result<()> {
        agree(&mut self.commit, r.commit.clone())?;
        agree(&mut self.artifact.size, r.size)
    }
}
