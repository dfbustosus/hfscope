use hfscope::formats::{inspect, InspectError, Report};
use hfscope::transport::inspect_ranges;
use std::{io, ops::RangeInclusive};

const CAP: u64 = 64 << 20;

// Enforce the order, inclusive endpoints and buffer bound even on error paths.
fn expect_requests(
    file_len: u64,
    expected: &[RangeInclusive<u64>],
    mut reply: impl FnMut(usize, &mut [u8]) -> io::Result<usize>,
) -> Result<Report, InspectError> {
    let mut calls = 0;
    let result = inspect_ranges(file_len, |range, buf| {
        let want = expected.get(calls).expect("unexpected extra request");
        assert_eq!(&range, want);
        assert_eq!(buf.len() as u64, want.end() - want.start() + 1);
        calls += 1;
        reply(calls - 1, buf)
    });
    assert_eq!(calls, expected.len(), "missing request");
    result
}

#[test]
fn one_kib_header_reads_only_prefix_and_header_and_matches_local_report() {
    let mut frame = 1024_u64.to_le_bytes().to_vec();
    frame.extend_from_slice(
        br#"{"a":{"dtype":"F32","shape":[2],"data_offsets":[0,8]},
             "b":{"dtype":"U8","shape":[3056],"data_offsets":[8,3064]}}"#,
    );
    frame.resize(1032, b' '); // The remaining 3064 bytes exist only in the declared size.
    let local = inspect(frame.as_slice(), 4096).unwrap();

    let bodies = [&frame[..8], &frame[8..]];
    let mut delivered = 0;
    let report = expect_requests(4096, &[0..=7, 8..=1031], |i, buf| {
        let body = bodies[i];
        buf.copy_from_slice(body);
        delivered += body.len();
        Ok(body.len())
    })
    .unwrap();

    assert_eq!(delivered, 1032);
    assert_eq!(report, local); // Includes names, dtype, shape and payload-relative offsets.
}

#[test]
fn short_file_never_requests_a_prefix() {
    for file_len in 0..8 {
        let result = inspect_ranges(file_len, |_, _| panic!("requested prefix for S={file_len}"));
        assert!(result.is_err());
    }
}

#[test]
fn invalid_length_stops_after_prefix() {
    for (n, file_len) in [
        (0, 4096),
        (1, 8),
        (1024, 1031),
        (CAP + 1, u64::MAX),
        (u64::MAX, u64::MAX),
    ] {
        let result = expect_requests(file_len, std::slice::from_ref(&(0..=7)), |_, buf| {
            buf.copy_from_slice(&n.to_le_bytes());
            Ok(8)
        });
        assert!(result.is_err(), "accepted N={n} for S={file_len}");
    }
}

#[test]
fn exact_cap_excludes_prefix_and_includes_json_padding() {
    let mut delivered = 0;
    let report = expect_requests(8 + CAP, &[0..=7, 8..=7 + CAP], |i, buf| {
        if i == 0 {
            buf.copy_from_slice(&CAP.to_le_bytes());
        } else {
            buf[..2].copy_from_slice(b"{}");
            buf[2..].fill(b' '); // Synthesize directly into the caller's sole header buffer.
        }
        delivered += buf.len() as u64;
        Ok(buf.len())
    })
    .unwrap();
    assert_eq!(delivered, 8 + CAP);
    assert_eq!((report.header_bytes, report.payload_bytes), (CAP, 0));
}

#[test]
fn small_header_can_describe_a_u64_max_file() {
    let n = 128_u64;
    let payload = u64::MAX - 8 - n;
    let json =
        format!(r#"{{"t":{{"dtype":"U8","shape":[{payload}],"data_offsets":[0,{payload}]}}}}"#);
    let report = expect_requests(u64::MAX, &[0..=7, 8..=135], |i, buf| {
        if i == 0 {
            buf.copy_from_slice(&n.to_le_bytes());
        } else {
            buf.fill(b' ');
            buf[..json.len()].copy_from_slice(json.as_bytes());
        }
        Ok(buf.len())
    })
    .unwrap();
    assert_eq!(report.payload_bytes, payload);
    assert_eq!(report.tensors["t"].end, payload);
}

#[test]
fn invalid_layout_rejected_after_two_exact_replies() {
    // Empty tensor map, but the declared file has one unindexed payload byte.
    let result = expect_requests(11, &[0..=7, 8..=9], |i, buf| {
        let prefix = 2_u64.to_le_bytes();
        let body: &[u8] = if i == 0 { &prefix } else { b"{}" };
        buf.copy_from_slice(body);
        Ok(body.len())
    });
    assert!(result.is_err());
}

#[test]
fn non_exact_or_failed_reply_stops_at_that_request() {
    let intervals = [0..=7, 8..=10];
    let prefix = 3_u64.to_le_bytes();
    let bodies: [&[u8]; 2] = [&prefix, b"{} "];
    for bad in 0..2 {
        let len = bodies[bad].len();
        for reply in [Ok(len - 1), Ok(len + 1), Err(io::ErrorKind::Interrupted)] {
            let result = expect_requests(11, &intervals[..=bad], |i, buf| {
                let body = bodies[i];
                let count = if i == bad { reply? } else { body.len() };
                // Benign unused byte: ignoring a short count would leave a parseable frame.
                buf.fill(if i == 0 { 0 } else { b' ' });
                let copied = count.min(buf.len());
                buf[..copied].copy_from_slice(&body[..copied]);
                Ok(count) // Report the body count even if only part of it fits.
            });
            match (reply, result.unwrap_err()) {
                (Ok(n), InspectError::TruncatedPrefix) if n < len && bad == 0 => {}
                (Ok(n), InspectError::TruncatedHeader) if n < len && bad == 1 => {}
                (Ok(n), InspectError::Read(e)) if n > len => {
                    assert_eq!(e.kind(), io::ErrorKind::InvalidData);
                }
                (Err(kind), InspectError::Read(e)) => assert_eq!(e.kind(), kind),
                (_, err) => panic!("unexpected {err:?} for {reply:?} on request {bad}"),
            }
        }
    }
}
