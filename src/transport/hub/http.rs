//! One-operation HTTP state. Redirects return here before any body reader is
//! constructed. A fresh request never inherits headers from its predecessor.

use super::{
    error::rejected_status,
    head_limit::{HeadLimit, MAX_HEAD},
    headers::{self, Identity},
    invalid,
    metadata::{Resolved, MAX_METADATA},
    Budget,
};
use std::{
    io::{self, Read},
    ops::RangeInclusive,
};
use ureq::{
    http::{Response, Version},
    unversioned::{
        resolver::DefaultResolver,
        transport::{Connector, DefaultConnector},
    },
    Agent, Body,
};
use url::Url;

const MAX_REDIRECTS: u64 = 5;
const CHUNK: usize = 16 * 1024;

#[derive(Default)]
pub(super) struct Counts {
    pub metadata: u64,
    pub artifact: u64,
    pub requests: u64,
    pub ranges: u64,
    pub redirects: u64,
}

pub(super) struct Client<'a> {
    base: &'a Url,
    storage: &'a [Url],
    agent: Agent,
    budget: Budget<'a>,
    pub counts: Counts,
}

impl<'a> Client<'a> {
    pub fn new(base: &'a Url, storage: &'a [Url], budget: Budget<'a>) -> Self {
        let config = Agent::config_builder()
            .https_only(base.scheme() == "https") // only private loopback fixtures use HTTP
            .proxy(None)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_idle_connections(0)
            .max_idle_connections_per_host(0)
            .input_buffer_size(MAX_HEAD)
            .max_response_header_size(MAX_HEAD)
            .build();
        let agent = Agent::with_parts(
            config,
            DefaultConnector::new().chain(HeadLimit),
            DefaultResolver::default(),
        );
        Self {
            base,
            storage,
            agent,
            budget,
            counts: Counts::default(),
        }
    }

    pub(super) fn allowed(&self, url: &Url, metadata: bool) -> bool {
        url.scheme() == self.base.scheme()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && (url.origin() == self.base.origin()
                || (!metadata && self.storage.iter().any(|s| s.origin() == url.origin())))
    }

    fn get(
        &mut self,
        mut url: Url,
        range: Option<&str>,
        ids: &mut Identity,
    ) -> io::Result<(Response<Body>, Option<u64>)> {
        let metadata = range.is_none();
        for hops in 0..=MAX_REDIRECTS {
            if !self.allowed(&url, metadata) {
                return Err(invalid("disallowed Hub redirect"));
            }
            let mut req = self
                .agent
                .get(url.as_str())
                .header("Accept-Encoding", "identity")
                .header("Connection", "close");
            if let Some(r) = range {
                req = req.header("Range", r);
            }
            let timeout = self.budget.remaining()?;
            self.counts.requests += 1;
            self.counts.ranges += u64::from(!metadata);
            let res = req
                .config()
                .timeout_global(Some(timeout))
                .build()
                .call()
                .map_err(request_error)?;
            self.budget.remaining()?;
            let status = res.status().as_u16();
            let redirect = matches!(status, 301 | 302 | 303 | 307 | 308);
            let expected = if metadata { 200 } else { 206 };
            if !redirect && status != expected {
                return Err(rejected_status(status));
            }
            let h = res.headers();
            let len = headers::framing(h, redirect && res.version() == Version::HTTP_11)?;
            ids.observe(h, metadata, url.origin(), redirect)?;
            if metadata && len.is_some_and(|n| n > MAX_METADATA as u64) {
                return Err(invalid("Hub metadata exceeds byte limit"));
            }
            if (metadata || redirect) && h.contains_key("content-range") {
                return Err(invalid("unexpected Content-Range"));
            }
            if !redirect {
                return Ok((res, len));
            }
            if hops == MAX_REDIRECTS {
                return Err(invalid("too many Hub redirects"));
            }
            let location = headers::one(h, "location")?
                .filter(|v| !v.is_empty())
                .ok_or_else(|| invalid("missing redirect location"))?;
            // Do not normalize backslashes, whitespace, or empty userinfo into
            // an apparently credential-free Location. Signed queries stay opaque.
            if !location.bytes().all(|b| b.is_ascii_graphic())
                || location.contains('\\')
                || location
                    .split(['?', '#'])
                    .next()
                    .unwrap_or("")
                    .contains('@')
            {
                return Err(invalid("unsupported redirect location"));
            }
            url = url
                .join(location)
                .map_err(|_| invalid("invalid redirect location"))?;
            if !self.allowed(&url, metadata) {
                return Err(invalid("disallowed Hub redirect"));
            }
            self.counts.redirects += 1;
            // Drop response (and unpooled connection), never drain a redirect.
        }
        unreachable!("the final hop returns or rejects")
    }

    pub fn metadata(&mut self, url: Url, ids: &mut Identity) -> io::Result<Vec<u8>> {
        let (res, len) = self.get(url, None, ids)?;
        // Only the final API response's Content-Length describes the JSON.
        // X-Linked-Size is a consistency claim, never HTTP body framing.
        if let Some(n) = len {
            ids.bind_metadata_size(n)?;
        }
        let limit = len.map_or(MAX_METADATA, |n| n as usize); // checked by get
        let mut body = res.into_body().into_reader();
        let mut bytes = Vec::with_capacity(len.map_or(CHUNK, |_| limit));
        let mut chunk = [0; CHUNK];
        while bytes.len() < limit {
            let n = (limit - bytes.len()).min(CHUNK);
            let n = read(self.budget, &mut body, &mut chunk[..n])?;
            if n == 0 {
                break;
            }
            self.counts.metadata += n as u64;
            bytes.extend_from_slice(&chunk[..n]);
        }
        if len.is_some() && bytes.len() != limit {
            return Err(invalid("incomplete Hub metadata"));
        }
        // Without Content-Length at the exact limit, we cannot establish EOF
        // without risking delivery of one out-of-budget byte. Fail closed.
        if len.is_none() && bytes.len() == limit {
            return Err(invalid("Hub metadata reached unframed byte limit"));
        }
        ids.bind_metadata_size(bytes.len() as u64)?;
        self.budget.remaining()?;
        Ok(bytes)
    }

    pub fn range(
        &mut self,
        url: &Url,
        resolved: &Resolved,
        ids: &mut Identity,
        range: RangeInclusive<u64>,
        dst: &mut [u8],
    ) -> io::Result<usize> {
        // M1 has already bounded N and reserved a buffer for this exact interval.
        let interval = format!("{}-{}", range.start(), range.end());
        let (res, len) = self.get(url.clone(), Some(&format!("bytes={interval}")), ids)?;
        let expected = format!("bytes {interval}/{}", resolved.size);
        if headers::one(res.headers(), "content-range")? != Some(&expected)
            || len != Some(dst.len() as u64)
        {
            return Err(invalid("artifact range or length mismatch"));
        }
        let mut body = res.into_body().into_reader();
        let mut delivered = 0;
        while delivered < dst.len() {
            let end = dst.len().min(delivered + CHUNK);
            let n = read(self.budget, &mut body, &mut dst[delivered..end])?;
            if n == 0 {
                break;
            }
            self.counts.artifact += n as u64;
            delivered += n;
        }
        self.budget.remaining()?;
        Ok(delivered)
    }
}

fn read(budget: Budget<'_>, reader: &mut impl Read, dst: &mut [u8]) -> io::Result<usize> {
    budget.remaining()?;
    reader
        .read(dst)
        .map_err(|e| io::Error::new(e.kind(), "Hub response body read failed"))
}

fn request_error(e: ureq::Error) -> io::Error {
    match e {
        ureq::Error::Timeout(_) => io::Error::new(io::ErrorKind::TimedOut, "Hub request timed out"),
        ureq::Error::LargeResponseHeader(_, _) => {
            invalid("HTTP response header exceeds byte limit")
        }
        _ => io::Error::other("Hub request failed"),
    }
}
