use anyhow::{ensure, Context, Result};
use std::{
    io::Write,
    process::{Command, Stdio},
};
pub fn output(bin: &str, args: &[&str], input: Option<&[u8]>) -> Result<String> {
    let mut child = Command::new(bin)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Could not run {bin}"))?;
    if let Some(bytes) = input {
        child
            .stdin
            .take()
            .context("Missing stdin")?
            .write_all(bytes)?;
    }
    let result = child.wait_with_output()?;
    // VPN tools sometimes include configuration lines and keys in their diagnostics.
    let reason = if matches!(bin, "awg" | "xray") {
        String::new()
    } else {
        String::from_utf8_lossy(&result.stderr)
            .chars()
            .take(280)
            .collect()
    };
    ensure!(
        result.status.success(),
        "{bin} {} failed ({}). {reason}",
        args.first().unwrap_or(&""),
        result.status
    );
    Ok(String::from_utf8(result.stdout)?.trim().to_owned())
}
pub fn run(bin: &str, args: &[&str]) -> Result<()> {
    output(bin, args, None)?;
    Ok(())
}
