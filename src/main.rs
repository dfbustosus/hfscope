#![forbid(unsafe_code)]

mod cli_output;

use hfscope::transport::hub::{diagnostic, inspect_public, HubFile, HubInspection};
use hfscope::{inspect_file, inspect_reader};
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::process::ExitCode;

const USAGE: &str = "Usage:
  hfscope inspect --demo
  hfscope inspect [--] <file.safetensors>
  hfscope inspect hf://OWNER/REPO[@REV]/path.safetensors";

enum Failure {
    Usage,
    Input(String),
    Output(io::Error),
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    execute(
        &args,
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
        inspect_public,
    )
}

fn execute(
    args: &[OsString],
    out: &mut impl Write,
    err: &mut impl Write,
    remote: impl FnOnce(&HubFile) -> io::Result<HubInspection>,
) -> ExitCode {
    let result = run(args, out, remote).and_then(|()| out.flush().map_err(Failure::Output));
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
    writeln!(
        out,
        "Inspect one local or public Hub Safetensors header without requesting tensor values.\n\n{USAGE}\n\n\
        Use --demo for the bundled synthetic file. Use -- to force a literal local path,\n\
        even one beginning with '-' or 'hf://'.\n\
        OWNER, REPO, REV and path.safetensors are placeholders for a public model file.\n\
        Omit @REV for main; do not type the brackets."
    )
    .map_err(Failure::Output)
}

fn run(
    args: &[OsString],
    out: &mut impl Write,
    remote: impl FnOnce(&HubFile) -> io::Result<HubInspection>,
) -> Result<(), Failure> {
    let rest = match args {
        [flag] if wants_help(flag) => return help(out),
        [cmd, rest @ ..] if cmd == "inspect" => rest,
        _ => return Err(Failure::Usage),
    };
    let path = match rest {
        [flag] if wants_help(flag) => return help(out),
        [flag] if flag == "--demo" => {
            let bytes = demo();
            let inspected = inspect_reader(bytes.as_slice(), bytes.len() as u64)
                .map_err(|e| Failure::Input(e.to_string()))?;
            return cli_output::local(out, "bundled demo", &inspected).map_err(Failure::Output);
        }
        [arg] if arg.as_encoded_bytes().starts_with(b"hf://") => {
            let file =
                HubFile::parse(arg.to_str().ok_or(Failure::Usage)?).map_err(|_| Failure::Usage)?;
            let inspected = remote(&file).map_err(|e| Failure::Input(diagnostic(&e).into()))?;
            return cli_output::hub(out, &inspected).map_err(Failure::Output);
        }
        [path] if !path.as_encoded_bytes().starts_with(b"-") => path,
        [sep, path] if sep == "--" => path,
        _ => return Err(Failure::Usage),
    };
    let inspected = inspect_file(path).map_err(|e| Failure::Input(e.to_string()))?;
    cli_output::local(out, "local file", &inspected).map_err(Failure::Output)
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

#[cfg(test)]
mod tests {
    use super::*;
    use hfscope::formats;
    use std::io::Read;

    fn dispatch(
        target: &str,
        remote: impl FnOnce(&HubFile) -> io::Result<HubInspection>,
    ) -> (ExitCode, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args = ["inspect".into(), target.into()];
        let code = execute(&args, &mut out, &mut err, remote);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    const TARGET: &str = "hf://fixture-owner/repo@v1/sub/model.safetensors";

    #[test]
    fn hub_dispatch_renders_pinned_report_and_separate_observed_counts() {
        let header = br#"{"w\n\u001b":{"dtype":"U8","shape":[1],"data_offsets":[0,1]}}"#;
        let n = header.len() as u64;
        let (code, out, err) = dispatch(TARGET, |_| {
            let prefix = n.to_le_bytes();
            let report =
                formats::inspect(prefix.as_slice().chain(header.as_slice()), 8 + n + 1).unwrap();
            Ok(HubInspection {
                report,
                commit: "ab".repeat(20),
                metadata_bytes: 347,
                artifact_bytes: 8 + n,
                requests: 6,
                range_requests: 4,
                redirects: 3,
            })
        });
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(err.is_empty());
        for line in [
            format!("Immutable commit: {}", "ab".repeat(20)),
            "Hub metadata JSON body bytes read: 347".into(),
            format!("Artifact bytes read (prefix + header): {}", 8 + n),
            format!("JSON header bytes: {n}"),
            "HTTP GETs (including redirect hops): 6".into(),
            "GETs with Range (including redirect hops): 4".into(),
            "Redirect hops followed: 3".into(),
            "Payload bytes described: 1".into(),
            "Payload bytes read: 0".into(),
            "\"w\\n\\u{1b}\"\tU8\t[1]\t[0, 1)".into(),
        ] {
            assert!(
                out.lines().any(|s| s == line),
                "missing {line:?} in {out:?}"
            );
        }
        assert!(!out.contains("://") && !out.contains("fixture-owner"));
    }

    #[test]
    fn rejected_hub_inspections_emit_only_redacted_diagnostics() {
        for (kind, message) in [
            (io::ErrorKind::TimedOut, "Hub inspection timed out"),
            (
                io::ErrorKind::InvalidData,
                "invalid Hub response or remote Safetensors file",
            ),
            (io::ErrorKind::ConnectionRefused, "Hub inspection failed"),
        ] {
            let (code, out, err) = dispatch(TARGET, |_| {
                Err(io::Error::new(kind, "?signature=fixture-secret\n\x1b"))
            });
            assert_eq!(code, ExitCode::FAILURE);
            assert!(out.is_empty());
            assert_eq!(err, format!("hfscope: {message}\n"));
        }
    }

    #[test]
    fn bad_hub_descriptor_never_calls_inspector() {
        let (code, out, err) = dispatch("hf://fixture-owner/repo@/model.safetensors", |_| {
            panic!("unexpected inspection")
        });
        assert_eq!(code, ExitCode::from(2));
        assert!(out.is_empty() && !err.contains("fixture-owner"));
    }

    #[test]
    fn separator_bypasses_remote_even_for_a_valid_descriptor() {
        let local = |args: &[OsString]| {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = execute(args, &mut out, &mut err, |_| {
                panic!("unexpected inspection")
            });
            (code, out, err)
        };
        // Both spellings name the same local path, whether it exists or not.
        assert_eq!(
            local(&["inspect".into(), "--".into(), TARGET.into()]),
            local(&["inspect".into(), format!("./{TARGET}").into()])
        );
    }
}
