//! Thin non-interactive `git` command runner.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use crate::GitError;

/// Raw output captured from a `git` invocation.
#[derive(Clone, Debug)]
pub struct GitOutput {
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl GitOutput {
    /// Whether the command exited with code 0.
    pub fn success(&self) -> bool {
        self.status == Some(0)
    }

    /// Decode stdout strictly as UTF-8, trimming trailing newlines.
    pub fn stdout_trimmed(&self) -> Result<String, GitError> {
        Ok(String::from_utf8(self.stdout.clone())?
            .trim_end_matches(['\r', '\n'])
            .to_string())
    }
}

/// Run `git` in `cwd` and return raw output regardless of exit code.
pub fn run_git_raw(cwd: &Path, args: &[&str], stdin: Option<&[u8]>) -> Result<GitOutput, GitError> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(cwd)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd.spawn()?;
    if let Some(bytes) = stdin
        && let Some(mut pipe) = child.stdin.take()
    {
        pipe.write_all(bytes)?;
    }
    let output: Output = child.wait_with_output()?;
    Ok(GitOutput {
        status: output.status.code(),
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
    })
}

/// Run `git` in `cwd`, returning an error on non-zero exit status.
pub fn run_git(cwd: &Path, args: &[&str]) -> Result<GitOutput, GitError> {
    let out = run_git_raw(cwd, args, None)?;
    if !out.success() {
        return Err(GitError::CommandFailed {
            args: args.join(" "),
            code: out.status,
            stderr: out.stderr,
        });
    }
    Ok(out)
}

/// Run `git` with stdin bytes, returning an error on non-zero exit status.
pub fn run_git_stdin(cwd: &Path, args: &[&str], stdin: &[u8]) -> Result<GitOutput, GitError> {
    let out = run_git_raw(cwd, args, Some(stdin))?;
    if !out.success() {
        return Err(GitError::CommandFailed {
            args: args.join(" "),
            code: out.status,
            stderr: out.stderr,
        });
    }
    Ok(out)
}
