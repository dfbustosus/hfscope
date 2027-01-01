#![forbid(unsafe_code)]

use hfscope::formats::{self, Report};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage:
  hfscope inspect --demo
  hfscope inspect [--] <file.safetensors>";

enum Failure {
    Usage,
    Input(String),
    Output(io::Error),
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let mut out = io::stdout().lock();
    let result = run(&args, &mut out).and_then(|()| out.flush().map_err(Failure::Output));
    let mut err = io::stderr().lock();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Usage) => {
            let _ = writeln!(err, "hfscope: invalid arguments\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Input(message)) => {
            // A parser diagnostic can quote user-controlled JSON keys.
            let _ = writeln!(err, "hfscope: {}", message.escape_debug());
            ExitCode::FAILURE
        }
        Err(Failure::Output(e)) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(Failure::Output(e)) => {
            let _ = writeln!(err, "hfscope: writing stdout: {e}");
            ExitCode::FAILURE
        }
    }
}

fn wants_help(arg: &OsStr) -> bool {
    arg == "-h" || arg == "--help"
}

fn help(out: &mut impl Write) -> Result<(), Failure> {
    writeln!(out, "Inspect one local Safetensors header without reading tensor values.\n\n{USAGE}\n\nUse --demo for a bundled synthetic file, or -- before a path beginning with '-'.")
        .map_err(Failure::Output)
}

fn run(args: &[OsString], out: &mut impl Write) -> Result<(), Failure> {
    let rest = match args {
        [flag] if wants_help(flag) => return help(out),
        [cmd, rest @ ..] if cmd == "inspect" => rest,
        _ => return Err(Failure::Usage),
    };
    let path = match rest {
        [flag] if wants_help(flag) => return help(out),
        [flag] if flag == "--demo" => {
            let bytes = demo();
            return inspect(bytes.as_slice(), bytes.len() as u64, "bundled demo", out);
        }
        [path] if !path.as_encoded_bytes().starts_with(b"-") => path,
        [sep, path] if sep == "--" => path,
        _ => return Err(Failure::Usage),
    };
    let path = Path::new(path);
    // Refuse stable FIFOs/devices before opening. Use the handle, not this
    // preflight stat, as the source of truth about the opened file's length.
    regular_len(fs::metadata(path))?;
    let file = File::open(path).map_err(|e| Failure::Input(format!("opening input: {e}")))?;
    let len = regular_len(file.metadata())?;
    inspect(file, len, "local file", out)
}

fn regular_len(metadata: io::Result<fs::Metadata>) -> Result<u64, Failure> {
    let metadata = metadata.map_err(|e| Failure::Input(format!("checking input: {e}")))?;
    if !metadata.is_file() {
        return Err(Failure::Input("expected a local regular file".into()));
    }
    Ok(metadata.len())
}

fn demo() -> Vec<u8> {
    const HEADER: &[u8] = br#"{"weight":{"dtype":"F16","shape":[2,2],"data_offsets":[8,16]},"bias":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
    let n = HEADER.len().next_multiple_of(8);
    let mut bytes = (n as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(HEADER);
    bytes.resize(8 + n, b' ');
    bytes.extend_from_slice(&[0; 16]);
    bytes
}

fn inspect(reader: impl Read, len: u64, source: &str, out: &mut impl Write) -> Result<(), Failure> {
    // Take counts successful reads but does not buffer or read ahead.
    let mut counted = reader.take(len);
    let report = formats::inspect(&mut counted, len).map_err(|e| Failure::Input(e.to_string()))?;
    render(out, source, &report, len - counted.limit()).map_err(Failure::Output)
}

fn render(out: &mut impl Write, source: &str, r: &Report, read: u64) -> io::Result<()> {
    let metadata_read = read.min(8 + r.header_bytes);
    writeln!(out, "Safetensors inspection ({source})")?;
    writeln!(out, "JSON header bytes: {}", r.header_bytes)?;
    writeln!(out, "Metadata bytes read: {metadata_read}")?;
    writeln!(out, "Payload bytes described: {}", r.payload_bytes)?;
    writeln!(out, "Payload bytes read: {}", read - metadata_read)?;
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
