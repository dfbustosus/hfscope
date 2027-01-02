use hfscope::transport::hub::HubInspection;
use hfscope::{LocalInspection, Report};
use std::io::{self, Write};

pub(super) fn local(out: &mut impl Write, source: &str, h: &LocalInspection) -> io::Result<()> {
    let metadata_read = h.bytes_read.min(8 + h.report.header_bytes);
    writeln!(out, "Safetensors inspection ({source})")?;
    writeln!(out, "JSON header bytes: {}", h.report.header_bytes)?;
    writeln!(out, "Metadata bytes read: {metadata_read}")?;
    render_layout(out, &h.report, h.bytes_read - metadata_read)
}

pub(super) fn hub(out: &mut impl Write, h: &HubInspection) -> io::Result<()> {
    writeln!(out, "Safetensors inspection (public Hub file)")?;
    writeln!(out, "Immutable commit: {}", h.commit.escape_debug())?;
    writeln!(out, "HTTP GETs (including redirect hops): {}", h.requests)?;
    writeln!(
        out,
        "GETs with Range (including redirect hops): {}",
        h.range_requests
    )?;
    writeln!(out, "Redirect hops followed: {}", h.redirects)?;
    writeln!(
        out,
        "Read counts are application bytes, not network traffic."
    )?;
    writeln!(
        out,
        "Hub metadata JSON body bytes read: {}",
        h.metadata_bytes
    )?;
    writeln!(
        out,
        "Artifact bytes read (prefix + header): {}",
        h.artifact_bytes
    )?;
    writeln!(out, "JSON header bytes: {}", h.report.header_bytes)?;
    let payload_read = h.artifact_bytes - (8 + h.report.header_bytes);
    render_layout(out, &h.report, payload_read)
}

fn render_layout(out: &mut impl Write, r: &Report, payload_read: u64) -> io::Result<()> {
    writeln!(out, "Payload bytes described: {}", r.payload_bytes)?;
    writeln!(out, "Payload bytes read: {payload_read}")?;
    writeln!(out, "\nNAME\tDTYPE\tSHAPE\tPAYLOAD RANGE [start, end)")?;
    for (name, t) in &r.tensors {
        // Debug quotes the name and escapes controls, including tabs/newlines.
        writeln!(
            out,
            "{name:?}\t{}\t{:?}\t[{}, {})",
            t.dtype, t.shape, t.start, t.end
        )?;
    }
    Ok(())
}
