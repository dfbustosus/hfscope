use super::*;
use crate::formats;
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
use url::Url;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const HEADER: &[u8] = br#"{"w":{"dtype":"U8","shape":[1],"data_offsets":[0,1]}}"#;
const SIZE: usize = 1033;

/// A sequential HTTP/1.1 origin. Record only method/target and request headers;
/// scripts can send just the head of a rejected response, without a body.
struct Origin {
    url: Url,
    requests: Arc<Mutex<Vec<String>>>,
    done: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Origin {
    fn serve(mut reply: impl FnMut(usize, &mut TcpStream) + Send + 'static) -> Self {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let stop = done.clone();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let worker = thread::spawn(move || {
            for conn in listener.incoming() {
                let mut conn = conn.unwrap();
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let bound = Some(Duration::from_secs(2));
                conn.set_read_timeout(bound).unwrap();
                conn.set_write_timeout(bound).unwrap();
                let mut r = BufReader::new(&conn);
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    assert!(r.read_line(&mut head).unwrap() > 0 && head.len() < 16384);
                }
                let index = {
                    let mut log = log.lock().unwrap();
                    log.push(head);
                    log.len() - 1
                };
                reply(index, &mut conn);
            }
        });
        Self {
            url,
            requests,
            done,
            worker: Some(worker),
        }
    }
}

impl Drop for Origin {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        let _ = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, self.url.port().unwrap()));
        if let Err(e) = self.worker.take().unwrap().join() {
            if !thread::panicking() {
                std::panic::resume_unwind(e)
            }
        }
    }
}

fn metadata(size: usize) -> String {
    format!(
        r#"{{"id":"a/b","sha":"{SHA}","siblings":[{{"rfilename":"weights.safetensors","size":{size}}}]}}"#
    )
}

fn response(s: &mut TcpStream, code: &str, headers: &str, body: &[u8]) {
    if write!(s, "HTTP/1.1 {code}\r\nConnection: close\r\n{headers}\r\n").is_ok() {
        let _ = s.write_all(body);
    }
}

fn fixture_header() -> Vec<u8> {
    let mut header = HEADER.to_vec();
    header.resize(1024, b' ');
    header
}

fn file() -> HubFile {
    HubFile::parse("hf://a/b/weights.safetensors").unwrap()
}

fn ok_metadata(s: &mut TcpStream, size: usize) {
    let json = metadata(size);
    response(
        s,
        "200 OK",
        &format!("Content-Length: {}\r\n", json.len()),
        json.as_bytes(),
    );
}

fn partial(s: &mut TcpStream, interval: &str, size: usize, len: usize, extra: &str, bytes: &[u8]) {
    response(
        s,
        "206 Partial Content",
        &format!("Content-Range: bytes {interval}/{size}\r\nContent-Length: {len}\r\n{extra}"),
        bytes,
    );
}

fn inspect(hub: &Origin) -> io::Result<HubInspection> {
    inspect_at(
        &file(),
        &hub.url,
        &[],
        Duration::from_secs(2),
        &AtomicBool::new(false),
    )
}

#[test]
fn rejected_status_diagnostics_stop_at_the_failed_get() {
    for (code, fail_at, expected) in [
        (
            401,
            0,
            "anonymous Hub access denied; choose a publicly accessible repository and file",
        ),
        (
            403,
            1,
            "anonymous Hub access denied; choose a publicly accessible repository and file",
        ),
        (
            404,
            0,
            "Hub resource not found; check the repository, revision, and file path",
        ),
        (429, 2, "Hub rate limit reached; try again later"),
        (
            200,
            1,
            "server ignored the byte range; full download refused",
        ),
        (503, 0, "invalid Hub response or remote Safetensors file"),
        // Chunked framing is unsupported for accepted metadata too, but a
        // metadata 200 must not be described as an ignored range.
        (200, 0, "invalid Hub response or remote Safetensors file"),
    ] {
        let hub = Origin::serve(move |i, s| {
            if i == fail_at {
                response(s, "302 Found", "Location: /next?sig=fixture-query\r\n", b"");
            } else if i > fail_at {
                response(
                    s,
                    &format!("{code} fixture-reason"),
                    "Transfer-Encoding: chunked\r\nLocation: /fixture-location\r\n",
                    b"c\r\nfixture-body\r\n0\r\n\r\n",
                );
            } else if i == 0 {
                ok_metadata(s, SIZE);
            } else {
                partial(s, "0-7", SIZE, 8, "", &1024u64.to_le_bytes());
            }
        });
        let err = inspect(&hub).unwrap_err();
        assert_eq!(diagnostic(&err), expected, "status {code}, step {fail_at}");
        let detail = format!("{err}: {err:?}");
        for marker in ["fixture-", "127.0.0.1"] {
            assert!(!detail.contains(marker));
        }
        let requests = hub.requests.lock().unwrap();
        assert_eq!(requests.len(), fail_at + 2); // one redirect, no retry
        assert!(requests[fail_at + 1].starts_with("GET /next?sig=fixture-query HTTP/1.1\r\n"));
        for (i, request) in requests.iter().enumerate() {
            let request = request.to_ascii_lowercase();
            match i.min(fail_at) {
                0 => assert!(!request.contains("\r\nrange:")),
                1 => assert!(request.contains("\r\nrange: bytes=0-7\r\n")),
                _ => assert!(request.contains("\r\nrange: bytes=8-1031\r\n")),
            }
        }
    }
}

#[test]
fn diagnostic_never_trusts_io_error_text() {
    for (kind, expected) in [
        (io::ErrorKind::TimedOut, "Hub inspection timed out"),
        (
            io::ErrorKind::InvalidData,
            "invalid Hub response or remote Safetensors file",
        ),
        (io::ErrorKind::PermissionDenied, "Hub inspection failed"),
        (io::ErrorKind::NotFound, "Hub inspection failed"),
        (io::ErrorKind::Other, "Hub inspection failed"),
    ] {
        for text in [
            "404 fixture-body at /next?sig=fixture-query",
            "server ignored the byte range; full download refused",
        ] {
            let message: &'static str = diagnostic(&io::Error::new(kind, text));
            assert_eq!(message, expected);
        }
    }
}

#[test]
fn pinned_two_origins_match_local_and_count_only_delivered_bytes() {
    let storage = Origin::serve(|i, s| {
        let (bounds, bytes) = if i == 0 {
            ("0-7", 1024u64.to_le_bytes().to_vec())
        } else {
            ("8-1031", fixture_header())
        };
        response(s, "206 Partial Content", &format!("ETag: \"storage\"\r\nContent-Range: bytes {bounds}/{SIZE}\r\nContent-Length: {}\r\n", bytes.len()), &bytes);
    });
    let dest = storage.url.join("object").unwrap();
    let hub = Origin::serve(move |i, s| {
        if i == 0 {
            response(
                s,
                "200 OK",
                "ETag: \"json\"\r\nSet-Cookie: session=dummy\r\n",
                metadata(SIZE).as_bytes(),
            );
        } else {
            // The Hub signs a fresh redirect for each range; its ETag changes,
            // but the linked object and the storage representation do not.
            response(s, "302 Found", &format!("Location: {dest}?signature=fixture-{i}\r\nETag: \"redirect-{i}\"\r\nX-Repo-Commit: {SHA}\r\nX-Linked-Size: {SIZE}\r\nX-Linked-ETag: \"linked\"\r\nSet-Cookie: session=dummy\r\n"), b"");
        }
    });
    let inspected = inspect_at(
        &file(),
        &hub.url,
        std::slice::from_ref(&storage.url),
        Duration::from_secs(2),
        &AtomicBool::new(false),
    )
    .unwrap();
    let mut local = 1024u64.to_le_bytes().to_vec();
    local.extend(fixture_header());
    local.push(42);
    assert_eq!(
        inspected.report,
        formats::inspect(local.as_slice(), SIZE as u64).unwrap()
    );
    assert_eq!(inspected.commit, SHA);
    assert_eq!(
        (
            inspected.requests,
            inspected.range_requests,
            inspected.redirects
        ),
        (5, 4, 2)
    );
    assert_eq!(
        (inspected.metadata_bytes, inspected.artifact_bytes),
        (metadata(SIZE).len() as u64, 1032)
    );
    let h = hub.requests.lock().unwrap();
    let c = storage.requests.lock().unwrap();
    assert_eq!((h.len(), c.len()), (3, 2));
    assert!(h[0].starts_with("GET /api/models/a/b/revision/main?blobs=true HTTP/1.1\r\n"));
    assert!(!h[0].to_ascii_lowercase().contains("\r\nrange:"));
    for (i, range) in ["0-7", "8-1031"].iter().enumerate() {
        assert!(h[i + 1].starts_with(&format!(
            "GET /a/b/resolve/{SHA}/weights.safetensors HTTP/1.1\r\n"
        )));
        assert!(c[i].starts_with(&format!(
            "GET /object?signature=fixture-{} HTTP/1.1\r\n",
            i + 1
        )));
        for req in [&h[i + 1], &c[i]] {
            assert!(req
                .to_ascii_lowercase()
                .contains(&format!("\r\nrange: bytes={range}\r\n")));
        }
    }
    for req in h.iter().chain(c.iter()) {
        let req = req.to_ascii_lowercase();
        assert!(req.contains("\r\naccept-encoding: identity\r\n"));
        for forbidden in ["authorization:", "cookie:", "referer:"] {
            assert!(!req.contains(forbidden));
        }
    }
}

#[test]
fn follows_chunked_redirect_without_waiting_for_its_body() {
    let storage = Origin::serve(|_, s| partial(s, "8-1031", SIZE, 1024, "", &fixture_header()));
    let dest = storage.url.clone();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let hub = Origin::serve(move |i, s| match i {
        0 => ok_metadata(s, SIZE),
        1 => partial(s, "0-7", SIZE, 8, "", &1024u64.to_le_bytes()),
        _ => {
            response(
                s,
                "302 Found",
                &format!("Location: {dest}\r\nTransfer-Encoding: chunked\r\n"),
                b"",
            );
            // Only finish the redirect body after inspection has returned.
            if wait.recv_timeout(Duration::from_secs(3)).is_ok() {
                let _ = s.write_all(b"5\r\nmoved\r\n0\r\n\r\n");
            }
        }
    });
    let result = inspect_at(
        &file(),
        &hub.url,
        std::slice::from_ref(&storage.url),
        Duration::from_secs(2),
        &AtomicBool::new(false),
    );
    release.send(()).unwrap();
    let ok = result.unwrap();
    assert_eq!((ok.requests, ok.range_requests, ok.redirects), (4, 3, 1));
    assert_eq!(
        (ok.metadata_bytes, ok.artifact_bytes),
        (metadata(SIZE).len() as u64, 1032)
    );
}

#[test]
fn chunked_redirect_exception_requires_unambiguous_framing() {
    use ureq::http::{HeaderMap, HeaderValue};

    for (name, value) in [
        ("content-length", "0"),
        ("transfer-encoding", "chunked"),
        ("trailer", "ETag"),
    ] {
        let mut h = HeaderMap::new();
        h.insert("transfer-encoding", HeaderValue::from_static("chunked"));
        h.append(name, HeaderValue::from_static(value));
        assert!(headers::framing(&h, true).is_err());
    }
    let mut h = HeaderMap::new();
    h.insert(
        "transfer-encoding",
        HeaderValue::from_static("gzip, chunked"),
    );
    assert!(headers::framing(&h, true).is_err());
}

#[test]
fn ambient_dummy_credentials_and_proxy_are_not_used() {
    // Isolate the environment from other tests and never consult real Hub
    // credentials. If proxy policy regresses, even the dummy proxy is loopback.
    let test =
        "transport::hub::tests::pinned_two_origins_match_local_and_count_only_delivered_bytes";
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test])
        .env_clear()
        .env("HF_TOKEN", "dummy-token")
        .env("HUGGING_FACE_HUB_TOKEN", "dummy-token")
        .env("HTTP_PROXY", "http://dummy:dummy@127.0.0.1:1")
        .env("NO_PROXY", "")
        .output()
        .unwrap();
    assert!(
        result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed")
    );
}

#[test]
fn rejected_range_heads_do_not_enter_the_delivery_path() {
    const GOOD: &str = "Content-Range: bytes 0-7/1033\r\nContent-Length: 8\r\n";
    for (code, fields) in [
        ("200 OK", format!("Content-Length: {SIZE}\r\n")),
        ("416 Range Not Satisfiable", String::new()),
        ("206 Partial Content", GOOD.replace("0-7", "1-8")),
        ("206 Partial Content", GOOD.replace("0-7", "0-8")),
        ("206 Partial Content", GOOD.replace("1033", "*")),
        ("206 Partial Content", GOOD.replace("1033", "1034")),
        (
            "206 Partial Content",
            GOOD.replace("Length: 8", "Length: 7"),
        ),
        (
            "206 Partial Content",
            "Content-Range: bytes 0-7/1033\r\n".into(),
        ),
        (
            "206 Partial Content",
            format!("{GOOD}Content-Range: bytes 0-7/1033\r\n"),
        ),
        (
            "206 Partial Content",
            format!("{GOOD}Content-Encoding: gzip\r\n"),
        ),
        (
            "206 Partial Content",
            format!("{GOOD}Content-Type: Multipart/byteranges; boundary=test\r\n"),
        ),
        (
            "206 Partial Content",
            GOOD.replace("Content-Length: 8", "Transfer-Encoding: chunked"),
        ),
    ] {
        let hub = Origin::serve(move |_, s| response(s, code, &fields, b"rejected artifact body"));
        let cancel = AtomicBool::new(false);
        let budget = Budget {
            until: Instant::now() + Duration::from_secs(2),
            cancelled: &cancel,
        };
        let mut client = http::Client::new(&hub.url, &[], budget);
        let mut dst = [0xff; 8];
        let resolved = file().resolve(metadata(SIZE).as_bytes()).unwrap();
        let err = client
            .range(
                &hub.url,
                &resolved,
                &mut headers::Identity::default(),
                0..=7,
                &mut dst,
            )
            .unwrap_err();
        assert!(!format!("{err:?}").contains("rejected artifact body"));
        assert_eq!(dst, [0xff; 8]);
        assert_eq!(
            (
                client.counts.artifact,
                client.counts.requests,
                client.counts.ranges
            ),
            (0, 1, 1)
        );
        assert_eq!(hub.requests.lock().unwrap().len(), 1);
    }
}

#[test]
fn truncated_artifact_and_out_of_budget_prefix_have_no_fallback() {
    for (size, n, bytes) in [
        (7, 0u64, 0usize),
        (SIZE, 1024, 4),
        (SIZE, 0, 8),
        (SIZE, 1026, 8),
        (128 << 20, (64 << 20) + 1, 8),
    ] {
        let hub = Origin::serve(move |i, s| match i {
            0 => ok_metadata(s, size),
            _ => partial(s, "0-7", size, 8, "", &n.to_le_bytes()[..bytes]),
        });
        assert!(inspect(&hub).is_err());
        assert_eq!(
            hub.requests.lock().unwrap().len(),
            if size < 8 { 1 } else { 2 }
        );
    }
    let hub = Origin::serve(|i, s| match i {
        0 => ok_metadata(s, SIZE),
        1 => partial(s, "0-7", SIZE, 8, "", &1024u64.to_le_bytes()),
        _ => partial(s, "8-1031", SIZE, 1024, "", HEADER),
    });
    assert!(inspect(&hub).is_err());
    assert_eq!(hub.requests.lock().unwrap().len(), 3);
}

#[test]
fn metadata_redirect_linked_size_describes_json_not_sibling() {
    let api_size = metadata(SIZE).len();
    assert_ne!(api_size, SIZE);
    for with_content_length in [true, false] {
        let hub = Origin::serve(move |i, s| match i {
            0 => response(
                s,
                "307 Temporary Redirect",
                &format!(
                    "Location: /revision\r\nX-Linked-Size: {api_size}\r\nContent-Length: 0\r\n"
                ),
                b"",
            ),
            1 if with_content_length => ok_metadata(s, SIZE),
            1 => response(s, "200 OK", "", metadata(SIZE).as_bytes()),
            2 => partial(
                s,
                "0-7",
                SIZE,
                8,
                &format!("X-Linked-Size: {SIZE}\r\n"),
                &1024u64.to_le_bytes(),
            ),
            _ => partial(
                s,
                "8-1031",
                SIZE,
                1024,
                &format!("X-Linked-Size: {SIZE}\r\n"),
                &fixture_header(),
            ),
        });
        let ok = inspect(&hub).unwrap();
        assert_eq!(ok.commit, SHA);
        assert_eq!((ok.requests, ok.redirects, ok.range_requests), (4, 1, 2));
        assert_eq!(
            (ok.metadata_bytes, ok.artifact_bytes),
            (api_size as u64, 1032)
        );
    }
}

#[test]
fn every_metadata_hop_checks_headers_and_binds_claims_before_artifact() {
    let sibling_claim = format!("X-Linked-Size: {SIZE}\r\n");
    let oversized = format!("X-Linked-Size: {}\r\n", super::metadata::MAX_METADATA + 1);
    for (field, requests) in [
        ("Content-Encoding: gzip\r\n", 1),
        ("X-Repo-Commit: main\r\n", 1),
        (
            "X-Repo-Commit: 9876543210987654321098765432109876543210\r\n",
            2,
        ),
        (sibling_claim.as_str(), 2), // matches artifact, not the API body
        ("X-Linked-Size: 1\r\n", 2), // linked size does not delimit the API body
        (oversized.as_str(), 1),
        ("ETag: not-a-tag\r\n", 1),
        ("X-Linked-ETag: \"first\"\r\n", 2),
    ] {
        let redirect_fields = format!("Location: /revision\r\n{field}");
        let hub = Origin::serve(move |i, s| match i {
            0 => response(s, "307 Temporary Redirect", &redirect_fields, b""),
            1 => response(
                s,
                "200 OK",
                "X-Linked-ETag: \"second\"\r\n",
                metadata(SIZE).as_bytes(),
            ),
            _ => response(s, "404 Not Found", "", b""),
        });
        assert!(inspect(&hub).is_err());
        assert_eq!(hub.requests.lock().unwrap().len(), requests);
    }
}

#[test]
fn later_range_rejects_changed_commit_size_or_validator() {
    for changed in [
        "X-Repo-Commit: 9876543210987654321098765432109876543210\r\n",
        "X-Linked-Size: 1300\r\n",
        "ETag: \"other\"\r\n",
        "X-Linked-ETag: \"other\"\r\n",
        "ETag: \"stable\"\r\nETag: \"other\"\r\n",
    ] {
        let hub = Origin::serve(move |i, s| match i {
            0 => ok_metadata(s, SIZE),
            1 => partial(
                s,
                "0-7",
                SIZE,
                8,
                "ETag: \"stable\"\r\n",
                &1024u64.to_le_bytes(),
            ),
            _ => partial(s, "8-1031", SIZE, 1024, changed, &fixture_header()),
        });
        assert!(inspect(&hub).is_err());
        assert_eq!(hub.requests.lock().unwrap().len(), 3);
    }
}

#[test]
fn redirected_range_checks_storage_validator_and_every_hub_redirect() {
    for (hub_change, storage_change, storage_reads) in [(true, false, 1), (false, true, 2)] {
        let cdn = Origin::serve(move |i, s| {
            if i == 0 {
                partial(
                    s,
                    "0-7",
                    SIZE,
                    8,
                    "ETag: \"cdn\"\r\n",
                    &1024u64.to_le_bytes(),
                );
            } else {
                partial(
                    s,
                    "8-1031",
                    SIZE,
                    1024,
                    if storage_change {
                        "ETag: \"other\"\r\n"
                    } else {
                        "ETag: \"cdn\"\r\n"
                    },
                    &fixture_header(),
                );
            }
        });
        let url = cdn.url.clone();
        let hub = Origin::serve(move |i, s| {
            if i == 0 {
                ok_metadata(s, SIZE);
            } else {
                let tag = if i == 2 && hub_change {
                    "stale"
                } else {
                    "stable"
                };
                response(
                    s,
                    "302 Found",
                    &format!(
                        "Location: {url}?signed=private-marker\r\nX-Linked-ETag: \"{tag}\"\r\n"
                    ),
                    b"",
                );
            }
        });
        let err = inspect_at(
            &file(),
            &hub.url,
            std::slice::from_ref(&cdn.url),
            Duration::from_secs(2),
            &AtomicBool::new(false),
        )
        .unwrap_err();
        assert!(!format!("{err:?}").contains("private-marker"));
        assert_eq!(hub.requests.lock().unwrap().len(), 3);
        assert_eq!(cdn.requests.lock().unwrap().len(), storage_reads);
    }
}

#[test]
fn oversized_heads_and_metadata_bodies_stop_before_resolution() {
    let limit = super::metadata::MAX_METADATA;
    for case in 0..7 {
        let hub = Origin::serve(move |i, s| {
            if i != 0 {
                response(s, "404 Not Found", "", b"");
                return;
            }
            match case {
                0 => response(
                    s,
                    "200 OK",
                    &format!("Content-Length: {}\r\n", limit + 1),
                    b"",
                ),
                1 => {
                    let mut bytes = metadata(SIZE).into_bytes();
                    bytes.resize(limit + 1, b' ');
                    response(s, "200 OK", "", &bytes);
                }
                2 => response(
                    s,
                    "200 OK",
                    &format!("X-Pad: {}\r\n", "x".repeat(64 * 1024)),
                    metadata(SIZE).as_bytes(),
                ),
                3 => response(
                    s,
                    "200 OK",
                    "Content-Encoding: gzip\r\n",
                    metadata(SIZE).as_bytes(),
                ),
                4 => response(
                    s,
                    "200 OK",
                    "Content-Length: 4096\r\n",
                    metadata(SIZE).as_bytes(),
                ),
                5 => response(s, "200 OK", "Transfer-Encoding: chunked\r\n", b"0\r\n\r\n"),
                _ => {
                    let json = metadata(SIZE);
                    response(
                        s,
                        "200 OK",
                        &format!(
                            "Content-Length: {}\r\nX-Linked-Size: {SIZE}\r\n",
                            json.len()
                        ),
                        json.as_bytes(),
                    );
                }
            }
        });
        let cancel = AtomicBool::new(false);
        let budget = Budget {
            until: Instant::now() + Duration::from_secs(2),
            cancelled: &cancel,
        };
        let mut client = http::Client::new(&hub.url, &[], budget);
        assert!(client
            .metadata(
                file().metadata_url(&hub.url),
                &mut headers::Identity::default()
            )
            .is_err());
        assert_eq!(
            client.counts.metadata,
            match case {
                1 => limit as u64,
                4 => metadata(SIZE).len() as u64,
                _ => 0,
            }
        );
        assert_eq!(hub.requests.lock().unwrap().len(), 1);
    }
}

#[test]
fn accepts_exact_metadata_and_response_head_limits() {
    let limit = super::metadata::MAX_METADATA;
    let hub = Origin::serve(move |i, s| match i {
        0 => {
            let mut bytes = metadata(SIZE).into_bytes();
            bytes.resize(limit, b' ');
            let mut head = format!("HTTP/1.1 200 OK\r\nContent-Length: {limit}\r\nX-Pad: ");
            head.push_str(&"x".repeat(64 * 1024 - head.len() - 4));
            head.push_str("\r\n\r\n");
            s.write_all(head.as_bytes()).unwrap();
            let _ = s.write_all(&bytes);
        }
        1 => partial(s, "0-7", SIZE, 8, "", &1024u64.to_le_bytes()),
        _ => partial(s, "8-1031", SIZE, 1024, "", &fixture_header()),
    });
    let ok = inspect(&hub).unwrap();
    assert_eq!((ok.metadata_bytes, ok.requests), (limit as u64, 3));
}

#[test]
fn production_allowlist_is_exact_https_origin_not_host_suffix() {
    // Policy only; no DNS or external connection.
    let hub = Url::parse(HUB).unwrap();
    let storage = STORAGE.map(|s| Url::parse(s).unwrap());
    let cancel = AtomicBool::new(false);
    let budget = Budget {
        until: Instant::now(),
        cancelled: &cancel,
    };
    let client = http::Client::new(&hub, &storage, budget);
    assert!(client.allowed(&hub, true));
    for url in storage.iter() {
        assert!(client.allowed(url, false));
        assert!(!client.allowed(url, true));
    }
    for url in [
        "http://huggingface.co",
        "http://cdn-lfs.hf.co",
        "https://cdn-lfs.hf.co:444",
        "https://cdn-lfs.hf.co.example.invalid",
        "https://huggingface.co.invalid",
        "blob:https://huggingface.co/a",
    ] {
        assert!(!client.allowed(&Url::parse(url).unwrap(), false));
    }
}

#[test]
fn metadata_cannot_redirect_to_storage_and_artifact_cannot_add_an_origin_or_credentials() {
    let other = Origin::serve(|_, s| response(s, "404 Not Found", "", b""));
    for case in 0..3 {
        let mut url = other
            .url
            .join("private-path?signature=private-marker")
            .unwrap();
        if case == 2 {
            url.set_username("dummy-user").unwrap();
        }
        let hub = Origin::serve(move |i, s| {
            if i == 0 && case != 0 {
                ok_metadata(s, SIZE);
            } else {
                response(
                    s,
                    "302 Found",
                    &format!("Location: {url}\r\n"),
                    b"private-body",
                );
            }
        });
        let allow = if case == 1 {
            &[]
        } else {
            std::slice::from_ref(&other.url)
        };
        let err = inspect_at(
            &file(),
            &hub.url,
            allow,
            Duration::from_secs(2),
            &AtomicBool::new(false),
        )
        .unwrap_err();
        for marker in [
            "private-path",
            "private-marker",
            "dummy-user",
            "private-body",
            "127.0.0.1",
        ] {
            assert!(!format!("{err}: {err:?}").contains(marker));
        }
        assert_eq!(
            hub.requests.lock().unwrap().len(),
            if case == 0 { 1 } else { 2 }
        );
    }
    assert!(other.requests.lock().unwrap().is_empty());
}

#[test]
fn stops_after_five_redirects_per_logical_read() {
    for metadata_loop in [true, false] {
        let hub = Origin::serve(move |i, s| {
            if !metadata_loop && i == 0 {
                ok_metadata(s, SIZE);
            } else {
                response(s, "308 Permanent Redirect", "Location: /next\r\n", b"");
            }
        });
        assert!(inspect(&hub).is_err());
        assert_eq!(
            hub.requests.lock().unwrap().len(),
            if metadata_loop { 6 } else { 7 }
        );
    }
}

#[test]
fn unknown_tensor_key_is_not_exposed_by_remote_error_or_its_source() {
    let hub = Origin::serve(|i, s| match i {
        0 => ok_metadata(s, SIZE),
        1 => partial(s, "0-7", SIZE, 8, "", &1024u64.to_le_bytes()),
        _ => {
            let mut header = br#"{"w":{"https://private-marker?signature=dummy":1}}"#.to_vec();
            header.resize(1024, b' ');
            partial(s, "8-1031", SIZE, 1024, "", &header);
        }
    });
    let err = inspect(&hub).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    assert!(!format!("{err}: {err:?}").contains("private-marker"));
}

#[test]
fn deadline_includes_stalled_response_body() {
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let hub = Origin::serve(move |i, s| match i {
        0 => ok_metadata(s, SIZE),
        _ => {
            partial(s, "0-7", SIZE, 8, "", &[0]);
            // Only the inspection deadline can release the caller; the mock
            // does not fake EOF or time out before the client's blocked read.
            assert!(matches!(
                wait.recv_timeout(Duration::from_secs(3)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
            ));
        }
    });
    let err = inspect_at(
        &file(),
        &hub.url,
        &[],
        Duration::from_millis(250),
        &AtomicBool::new(false),
    )
    .unwrap_err();
    drop(release);
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    assert_eq!(hub.requests.lock().unwrap().len(), 2);
}

#[test]
fn ignored_range_does_not_wait_for_or_drain_the_full_body() {
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let hub = Origin::serve(move |i, s| {
        if i == 0 {
            ok_metadata(s, SIZE);
        } else {
            response(s, "200 OK", &format!("Content-Length: {SIZE}\r\n"), b"");
            assert!(matches!(
                wait.recv_timeout(Duration::from_secs(3)),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
            ));
        }
    });
    let err = inspect(&hub).unwrap_err();
    drop(release);
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        diagnostic(&err),
        "server ignored the byte range; full download refused"
    );
    assert_eq!(hub.requests.lock().unwrap().len(), 2);
}

#[test]
fn cancellation_before_request_and_mid_inspection_drops_the_result() {
    let cancelled = Arc::new(AtomicBool::new(true));
    let flag = cancelled.clone();
    let hub = Origin::serve(move |i, s| {
        if i == 0 {
            ok_metadata(s, SIZE);
        } else {
            flag.store(true, Ordering::Release);
            partial(s, "0-7", SIZE, 8, "", &1024u64.to_le_bytes());
        }
    });
    for (pre, count) in [(true, 0), (false, 2)] {
        cancelled.store(pre, Ordering::Release);
        let err =
            inspect_at(&file(), &hub.url, &[], Duration::from_secs(2), &cancelled).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert_eq!(hub.requests.lock().unwrap().len(), count);
    }
}
