//! Exercise the actual binary without a running cluster.
use std::process::Command;
fn binary() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_meshdrive"));
    c.env_clear();
    c
}
#[test]
fn help_and_completions() -> std::io::Result<()> {
    for args in [
        "--help",
        "--version",
        "nodes register --help",
        "download --help",
        "completion bash",
        "completion zsh",
        "completion fish",
        "completion powershell",
    ] {
        let out = binary().args(args.split_whitespace()).output()?;
        assert!(
            out.status.success() && out.stderr.is_empty() && !out.stdout.is_empty(),
            "{args}"
        );
    }
    Ok(())
}
#[test]
fn rejected_argument_is_not_echoed() -> std::io::Result<()> {
    let output = binary()
        .args(["login", "--json", "--token", "do-not-echo"])
        .output()?;
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let error: serde_json::Value = serde_json::from_slice(&output.stderr)?;
    assert_eq!(error["exit"], 2);
    assert!(!error.to_string().contains("do-not-echo"));
    Ok(())
}
#[test]
fn missing_and_untrusted_profiles_fail_closed() -> std::io::Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir()?;
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
    let path = dir.path().join("config");
    let run = || {
        binary()
            .arg("--config")
            .arg(&path)
            .args(["config", "show"])
            .output()
    };
    assert_eq!(run()?.status.code(), Some(6));
    std::fs::write(&path, "version=2\n[profiles]")?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    assert_eq!(run()?.status.code(), Some(2));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
    assert_eq!(run()?.status.code(), Some(6));
    let link = dir.path().join("link");
    symlink(&path, &link)?;
    assert_eq!(
        binary()
            .arg("--config")
            .arg(link)
            .args(["config", "validate"])
            .output()?
            .status
            .code(),
        Some(6)
    );
    Ok(())
}
