mod support;

use std::process::{Command, Output};
use support::FixtureDir;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_hfscope"))
}

fn success(output: Output) -> String {
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

fn failure(output: Output, code: i32) -> String {
    assert_eq!(output.status.code(), Some(code));
    assert!(output.stdout.is_empty());
    String::from_utf8(output.stderr).unwrap()
}

fn count(output: &str, label: &str) -> u64 {
    output
        .lines()
        .find_map(|line| line.strip_prefix(label))
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn demo_counts_metadata_and_lists_tensor_rows_in_name_order() {
    let inspect = || success(cli().args(["inspect", "--demo"]).output().unwrap());
    let out = inspect();
    assert_eq!(out, inspect());
    let header = count(&out, "JSON header bytes:");
    assert!(header > 0 && header.is_multiple_of(8));
    assert_eq!(count(&out, "Metadata bytes read:"), 8 + header);
    assert_eq!(count(&out, "Payload bytes described:"), 16);
    assert_eq!(count(&out, "Payload bytes read:"), 0);
    assert!(out.ends_with("\"bias\"\tF32\t[2]\t[0, 8)\n\"weight\"\tF16\t[2, 2]\t[8, 16)\n"));
}

#[test]
fn file_reads_padding_and_prints_control_characters_as_text() {
    let dir = FixtureDir::new();
    let header = br#"{"x\n\t\u001b":{"dtype":"U8","shape":[3],"data_offsets":[0,3]}}   "#;
    let file = dir.framed("--demo", header, &[0xff, 0xf1, 0xfd]);
    let out = success(
        cli()
            .current_dir(dir.path())
            .args(["inspect", "--", "--demo"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        out,
        success(cli().arg("inspect").arg(file).output().unwrap())
    );
    assert_eq!(count(&out, "JSON header bytes:"), header.len() as u64);
    assert_eq!(count(&out, "Metadata bytes read:"), 8 + header.len() as u64);
    assert_eq!(count(&out, "Payload bytes described:"), 3);
    assert_eq!(count(&out, "Payload bytes read:"), 0);
    assert!(out.ends_with("\"x\\n\\t\\u{1b}\"\tU8\t[3]\t[0, 3)\n"));
}

#[test]
fn bad_inputs_report_to_stderr_and_never_print_partial_tables() {
    let dir = FixtureDir::new();
    let bad = dir.framed("invalid.safetensors", br#"{"t":{"bad\n\u001b":0}}"#, &[]);
    let unindexed = dir.framed("trailing.safetensors", b"{}", &[1]);
    for (path, diagnostic) in [
        (dir.path().join("missing"), "input"),
        (dir.path().to_owned(), "regular file"),
        (bad, "invalid Safetensors header"),
        (unindexed, "SAF-001"),
    ] {
        let err = failure(cli().arg("inspect").arg(path).output().unwrap(), 1);
        assert!(err.contains(diagnostic), "{err:?}");
        assert!(!err.contains('\x1b'));
        assert_eq!(err.lines().count(), 1);
    }
}

#[test]
fn help_and_usage_distinguish_stdout_and_stderr() {
    for args in [&["--help"][..], &["-h"], &["inspect", "--help"]] {
        let out = success(cli().args(args).output().unwrap());
        assert!(out.contains("hfscope inspect --demo") && out.contains("<file"));
        assert!(out.contains("hf://OWNER/REPO[@REV]/path.safetensors"));
        assert!(out.contains("placeholders"));
    }
    for args in [
        &[][..],
        &["inspect"],
        &["inspect", "--"],
        &["inspect", "--bogus"],
        &["inspect", "--demo", "model.safetensors"],
        &["diff", "--demo"],
        &["--help", "extra"],
    ] {
        assert!(failure(cli().args(args).output().unwrap(), 2).contains("Usage:"));
    }
}

#[test]
fn malformed_hub_descriptor_is_usage_without_spilling_input() {
    let err = failure(
        cli()
            .args([
                "inspect",
                "hf://owner/repo/file.safetensors?secret=marker\n\x1b",
            ])
            .output()
            .unwrap(),
        2,
    );
    assert!(err.contains("Usage:"));
    assert!(!err.contains("marker") && !err.contains('\x1b'));
}

#[cfg(unix)]
#[test]
fn separator_treats_hub_looking_name_as_literal_local_file() {
    let dir = FixtureDir::new();
    // Not a valid descriptor, even if dispatch regresses: never a network test.
    std::fs::create_dir_all(dir.path().join("hf:/owner/repo")).unwrap();
    let name = "hf://owner/repo/literal file.safetensors";
    dir.framed(name, b"{}", &[]);
    let out = success(
        cli()
            .current_dir(dir.path())
            .args(["inspect", "--", name])
            .output()
            .unwrap(),
    );
    assert!(out.contains("Safetensors inspection (local file)"));
    assert_eq!(count(&out, "Metadata bytes read:"), 10);
}

#[cfg(unix)]
#[test]
fn non_utf8_path_argument_reaches_file_handling() {
    use std::os::unix::ffi::OsStrExt;
    let dir = FixtureDir::new();
    let path = dir.path().join(std::ffi::OsStr::from_bytes(b"model-\xff"));
    // Even filesystems that cannot store this filename must not panic or
    // misclassify it as invalid CLI syntax.
    let err = failure(cli().arg("inspect").arg(path).output().unwrap(), 1);
    assert!(err.contains("input"));
    // The same non-UTF-8 byte in an hf:// argument is a malformed descriptor.
    let uri = std::ffi::OsStr::from_bytes(b"hf://a/b/\xff.safetensors");
    assert!(failure(cli().arg("inspect").arg(uri).output().unwrap(), 2).contains("Usage:"));
}

#[test]
fn closed_stdout_pipe_is_not_a_panic_or_inspection_failure() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = cli()
        .args(["inspect", "--demo"])
        .stdout(writer)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
}
