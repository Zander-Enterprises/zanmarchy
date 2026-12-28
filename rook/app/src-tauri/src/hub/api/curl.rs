//! One request by the system's curl, as Rook has no TLS of its own. The address
//! and token go in on its input, where no other program can read them.

use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::ApiError;

/// A full path, so that no other `curl` on PATH is handed the token.
const PROGRAM: &str = "/usr/bin/curl";
/// The most an answer may hold.
pub(super) const MAX_BODY: usize = 256 * 1024;
/// What `--write-out` adds after the body: a line break and the status.
const TRAILER: usize = 4;

/// How curl is started.
pub(crate) struct Curl {
    pub program: &'static str,
    /// For the whole request.
    pub limit: Duration,
    #[cfg(test)]
    pub seam: Seam,
}

/// What tests change. None of it is in the shipped program.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Seam {
    /// Speaks plain http, and only that, for the loopback stand-in.
    pub plain_http: bool,
    /// Put into the child's environment.
    pub env: Vec<(&'static str, std::ffi::OsString)>,
    /// Arguments before curl's own, for a stand-in program.
    pub before: Vec<std::ffi::OsString>,
}

pub(crate) const SHIPPED: Curl = Curl {
    program: PROGRAM,
    limit: Duration::from_secs(5),
    #[cfg(test)]
    seam: Seam {
        plain_http: false,
        env: Vec::new(),
        before: Vec::new(),
    },
};

/// Stops and reaps the child, however the request ends.
pub(crate) struct Reaped(pub(crate) Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        // Neither does anything to a child that was reaped already.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Curl {
    /// The one scheme a request may use.
    pub(in crate::hub) fn scheme(&self) -> &'static str {
        #[cfg(test)]
        {
            if self.seam.plain_http {
                return "http";
            }
        }
        "https"
    }

    /// curl with no environment, so no proxy or other setting of Rook's reaches
    /// it. Redirects are followed only with `--location`, which is not given.
    pub(super) fn command(&self) -> Command {
        let mut command = Command::new(self.program);
        command.env_clear();
        #[cfg(test)]
        command
            .args(&self.seam.before)
            .envs(self.seam.env.iter().map(|(name, value)| (name, value)));
        command
            // First, so that no curlrc is read.
            .arg("-q")
            .args(["--silent", "--globoff", "--noproxy", "*"])
            .args(["--proto", &format!("={}", self.scheme())])
            .args(["--max-time", &self.limit.as_secs_f64().to_string()])
            .args(["--write-out", "\n%{http_code}", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        leave_no_core_dump(&mut command);
        command
    }

    /// The status and body of `url`, asked with `token`. Neither holds a line
    /// break: a parsed address has none, and `Files` refuses such a token.
    pub(super) fn get(&self, url: &str, token: &str) -> Result<(u16, Vec<u8>), ApiError> {
        self.send(url, token, "")
    }

    /// The same for a POST of `body`, which is JSON of Rook's own making. Sent
    /// once: curl is given no `--retry`.
    pub(super) fn post(
        &self,
        url: &str,
        token: &str,
        body: &str,
    ) -> Result<(u16, Vec<u8>), ApiError> {
        let header = quoted("Content-Type: application/json");
        // `data-raw`, which reads no file named with `@`.
        let more = format!("header = {header}\ndata-raw = {}\n", quoted(body));
        self.send(url, token, &more)
    }

    fn send(&self, url: &str, token: &str, more: &str) -> Result<(u16, Vec<u8>), ApiError> {
        let header = format!("Authorization: Bearer {token}");
        let config = format!(
            "url = {}\nheader = {}\n{more}",
            quoted(url),
            quoted(&header)
        );
        #[cfg(test)]
        crate::test_wall::require();
        let mut child = Reaped(self.command().spawn().map_err(|_| ApiError::NoCurl)?);
        // A curl that ended early is judged by how it ended.
        if let Some(mut input) = child.0.stdin.take() {
            let _ = input.write_all(config.as_bytes());
        }
        let output = self.read(&mut child.0)?;
        let status = child.0.wait().map_err(|_| ApiError::Unexpected)?;
        if !status.success() {
            return Err(failure(status.code()));
        }
        split_status(output)
    }

    /// All that the child writes, within the limit and by Rook's own count:
    /// curl's own limit on size misses an answer that states no length.
    fn read(&self, child: &mut Child) -> Result<Vec<u8>, ApiError> {
        let output = child.stdout.take().ok_or(ApiError::Unexpected)?;
        let most = MAX_BODY + TRAILER;
        let (sender, receiver) = mpsc::channel();
        // Read aside, so that Rook's clock can end a curl that outstays its own.
        // The thread ends with the child, whose end closes the pipe.
        let reader = thread::Builder::new().name(format!("curl-{}", child.id()));
        let spawned = reader.spawn(move || {
            let mut all = Vec::new();
            let ended = output.take(most as u64 + 1).read_to_end(&mut all);
            let _ = sender.send(ended.map(|_| all));
        });
        spawned.map_err(|_| ApiError::Unexpected)?;
        let all = receiver
            .recv_timeout(self.limit)
            .map_err(|_| ApiError::TimedOut)?
            .map_err(|_| ApiError::Unexpected)?;
        if all.len() > most {
            return Err(ApiError::Unexpected);
        }
        Ok(all)
    }
}

/// Keeps the child from writing a core dump, which would hold the token.
pub(crate) fn leave_no_core_dump(command: &mut Command) {
    // SAFETY: setrlimit is a bare system call, and nothing is allocated unless
    // it fails.
    unsafe {
        command.pre_exec(|| {
            let none = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            if libc::setrlimit(libc::RLIMIT_CORE, &none) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

/// `text` as a quoted value in a curl config, in which `\` escapes.
pub(crate) fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// What a curl that failed means, by its exit code.
pub(super) fn failure(code: Option<i32>) -> ApiError {
    match code {
        Some(28) => ApiError::TimedOut,
        // The name, the connection or TLS setup failed, or it hung up unheard.
        Some(6 | 7 | 35 | 52) => ApiError::Unreachable,
        Some(60) => ApiError::Certificate,
        _ => ApiError::Unexpected,
    }
}

/// The body, and the status that stands after it.
fn split_status(mut output: Vec<u8>) -> Result<(u16, Vec<u8>), ApiError> {
    let body = output
        .len()
        .checked_sub(TRAILER)
        .ok_or(ApiError::Unexpected)?;
    let status = std::str::from_utf8(&output[body..])
        .ok()
        .and_then(|line| line.strip_prefix('\n')?.parse().ok())
        .ok_or(ApiError::Unexpected)?;
    output.truncate(body);
    Ok((status, output))
}
