//! The download thread's state machine: one request, redirects, progress, retry, timeouts and
//! Cancel. Port of `Controller::download` / `fetchText` in `src/ui/Updater.cpp`; the stream itself
//! (curl on Linux, JUCE's WebInputStream, Windows sockets) is the host.

use crate::updater::download_progress;

/// Redirects followed before giving up.
pub const MAX_REDIRECTS: u32 = 5;
/// A quick request (the release list) gives up after this long.
pub const QUICK_TIMEOUT_MS: i64 = 20_000;
/// A download with no bytes for this long is retried, then given up.
pub const STALL_TIMEOUT_MS: i64 = 30_000;
/// Tries in all: the first and two retries.
pub const MAX_ATTEMPTS: u32 = 3;
/// The failure text of a download stopped by Cancel (never shown).
pub const CANCELLED: &str = crate::updater::CANCELLED_MARKER;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadRequest {
    pub url: String,
    pub dest: String,
    /// bytes, 0 = unknown
    pub expected: i64,
    /// a short overall timeout (the release list)
    pub quick: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadState {
    Idle,
    Connecting,
    Receiving,
    Retrying,
    Done,
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct DownloadJob {
    pub request: DownloadRequest,
    pub state: DownloadState,
    /// where the request is now (after redirects)
    pub effective_url: String,
    pub redirects: u32,
    pub attempts: u32,
    pub got: i64,
    pub total: i64,
    pub progress: f32,
    pub started_ms: i64,
    pub last_bytes_ms: i64,
}

impl DownloadJob {
    pub fn new(request: DownloadRequest) -> Self {
        DownloadJob {
            effective_url: request.url.clone(),
            request,
            state: DownloadState::Idle,
            redirects: 0,
            attempts: 0,
            got: 0,
            total: 0,
            progress: -1.0,
            started_ms: 0,
            last_bytes_ms: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadEvent {
    Started { now_ms: i64 },
    Connected { status: i32, location: Option<String>, total: i64, now_ms: i64 },
    Bytes { count: i64, now_ms: i64 },
    EndOfStream,
    StreamError { message: String, now_ms: i64 },
    Tick { now_ms: i64 },
    Cancel,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DownloadAction {
    Connect(String),
    FollowRedirect(String),
    /// The destination is truncated/created before the first read.
    OpenFile(String),
    Read,
    DeleteFile(String),
    Progress(f32),
    Retry { delay_ms: u64, url: String },
    Finished(DownloadOutcome),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadOutcome {
    Ok,
    Failed(String),
    Cancelled,
}

/// What a failed download says: the URL's answer or the stream's own reason.
pub fn http_failure(status: i32) -> String {
    if status == 0 { "no connection".to_string() } else { format!("HTTP {status}") }
}

/// The retry delay: 500 ms, then 1 s.
pub fn retry_delay(attempt: u32) -> u64 {
    500u64 << attempt.min(4)
}

/// One event into the job; the actions are what the host does next (connect, read, delete...).
pub fn step(job: &mut DownloadJob, event: DownloadEvent) -> Vec<DownloadAction> {
    use DownloadAction as A;
    use DownloadState as S;
    let mut out = Vec::new();
    match event {
        DownloadEvent::Started { now_ms } => {
            job.state = S::Connecting;
            job.started_ms = now_ms;
            job.last_bytes_ms = now_ms;
            out.push(A::DeleteFile(job.request.dest.clone()));
            out.push(A::Connect(job.effective_url.clone()));
        }
        DownloadEvent::Connected { status, location, total, now_ms } => {
            job.last_bytes_ms = now_ms;
            if status == 200 {
                job.state = S::Receiving;
                job.total = if total > 0 { total } else { job.request.expected };
                out.push(A::OpenFile(job.request.dest.clone()));
                out.push(A::Read);
            } else if matches!(status, 301 | 302 | 303 | 307 | 308) && location.as_deref().map(|l| !l.is_empty()).unwrap_or(false) {
                if job.redirects >= MAX_REDIRECTS {
                    job.state = S::Failed("too many redirects".into());
                    out.push(A::Finished(DownloadOutcome::Failed("too many redirects".into())));
                } else {
                    job.redirects += 1;
                    job.effective_url = location.unwrap();
                    job.state = S::Connecting;
                    out.push(A::FollowRedirect(job.effective_url.clone()));
                }
            } else {
                let why = http_failure(status);
                job.state = S::Failed(why.clone());
                out.push(A::Finished(DownloadOutcome::Failed(why)));
            }
        }
        DownloadEvent::Bytes { count, now_ms } => {
            if job.state != S::Receiving {
                return out;
            }
            job.got += count.max(0);
            job.last_bytes_ms = now_ms;
            job.progress = download_progress(job.got, job.total);
            out.push(A::Progress(job.progress));
            out.push(A::Read);
        }
        DownloadEvent::EndOfStream => {
            if job.state == S::Receiving {
                job.state = S::Done;
                if job.total > 0 {
                    job.progress = download_progress(job.got, job.total);
                }
                out.push(A::Finished(DownloadOutcome::Ok));
            }
        }
        DownloadEvent::StreamError { message, now_ms } => {
            job.last_bytes_ms = now_ms;
            out.extend(retry_or_fail(job, &message));
        }
        DownloadEvent::Tick { now_ms } => {
            if job.state == S::Connecting && job.request.quick && now_ms - job.started_ms > QUICK_TIMEOUT_MS {
                job.state = S::Failed("no connection".into());
                out.push(A::Finished(DownloadOutcome::Failed("no connection".into())));
            } else if job.state == S::Receiving && now_ms - job.last_bytes_ms > STALL_TIMEOUT_MS {
                out.extend(retry_or_fail(job, "the connection was lost"));
            }
        }
        DownloadEvent::Cancel => {
            job.state = S::Cancelled;
            out.push(A::DeleteFile(job.request.dest.clone()));
            out.push(A::Finished(DownloadOutcome::Cancelled));
        }
    }
    out
}

/// One chunk at a time from a live connection: the stream behind [`run_download_stream`].
/// An empty chunk is the end of the stream; an error is the stream's own reason.
pub trait ByteStream {
    fn read_chunk(&mut self) -> Result<Vec<u8>, String>;
}

/// What connecting answered: the status, a redirect's target and the total, plus the body.
pub struct ConnectedStream {
    pub status: i32,
    pub location: Option<String>,
    pub total: i64,
    pub source: Box<dyn ByteStream>,
}

/// Drives a [`DownloadJob`] over real connections: connect, follow redirects and retries, write
/// the body to the request's file as it arrives, and stop when `cancelled` says so. The actions
/// of [`step`] are run here (files, reads); `now_ms` is the host's clock.
pub fn run_download_stream(
    mut connect: impl FnMut(&str) -> Result<ConnectedStream, String>,
    job: &mut DownloadJob,
    now_ms: &mut dyn FnMut() -> i64,
    cancelled: &dyn Fn() -> bool,
) -> DownloadOutcome {
    use std::io::Write;
    let mut file: Option<std::fs::File> = None;
    let mut source: Option<Box<dyn ByteStream>> = None;
    let mut actions = step(job, DownloadEvent::Started { now_ms: now_ms() });
    let mut guard = 0u32;
    loop {
        guard += 1;
        if guard > 100_000 {
            return DownloadOutcome::Failed("no connection".into());
        }
        if cancelled() && !matches!(job.state, DownloadState::Cancelled | DownloadState::Done | DownloadState::Failed(_)) {
            actions = step(job, DownloadEvent::Cancel);
            continue;
        }
        let Some(action) = actions.first().cloned() else { break DownloadOutcome::Failed("no connection".into()) };
        actions.remove(0);
        match action {
            DownloadAction::Connect(url) | DownloadAction::FollowRedirect(url) => match connect(&url) {
                Ok(c) => {
                    source = Some(c.source);
                    actions = step(job, DownloadEvent::Connected { status: c.status, location: c.location, total: c.total, now_ms: now_ms() });
                }
                Err(e) => actions = step(job, DownloadEvent::StreamError { message: e, now_ms: now_ms() }),
            },
            DownloadAction::Retry { url, .. } => {
                source = None;
                actions = step(job, DownloadEvent::Started { now_ms: now_ms() });
                let _ = url;
            }
            DownloadAction::OpenFile(path) => {
                if let Some(parent) = std::path::Path::new(&path).parent() {
                    if !parent.as_os_str().is_empty() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                }
                file = std::fs::File::create(&path).ok();
                if file.is_none() {
                    actions = step(job, DownloadEvent::StreamError { message: format!("can't write {path}"), now_ms: now_ms() });
                }
            }
            DownloadAction::Read => {
                let event = match source.as_mut().map(|s| s.read_chunk()) {
                    Some(Ok(bytes)) if !bytes.is_empty() => {
                        let n = bytes.len() as i64;
                        match file.as_mut().map(|f| f.write_all(&bytes)) {
                            Some(Ok(())) | None => DownloadEvent::Bytes { count: n, now_ms: now_ms() },
                            Some(Err(_)) => DownloadEvent::StreamError { message: format!("can't write {}", job.request.dest), now_ms: now_ms() },
                        }
                    }
                    Some(Ok(_)) => DownloadEvent::EndOfStream,
                    Some(Err(e)) => DownloadEvent::StreamError { message: e, now_ms: now_ms() },
                    None => DownloadEvent::StreamError { message: "no connection".into(), now_ms: now_ms() },
                };
                actions = step(job, event);
            }
            DownloadAction::DeleteFile(path) => {
                file = None;
                let _ = std::fs::remove_file(&path);
            }
            DownloadAction::Progress(_) => {}
            DownloadAction::Finished(outcome) => {
                drop(file.take());
                if outcome != DownloadOutcome::Ok {
                    let _ = std::fs::remove_file(&job.request.dest);
                }
                return outcome;
            }
        }
    }
}

/// The curl program's arguments, as in `Controller::download` (the Linux path of Updater.cpp):
/// silent, follow redirects, 8 s to connect, the body to `dest`, the http code on stdout.
pub fn curl_args(url: &str, dest: &str, quick: bool, user_agent: &str) -> Vec<String> {
    let mut args: Vec<String> = ["-sS", "-L", "--connect-timeout", "8", "-A", user_agent, "-o", dest, "-w", "%{http_code}"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    if quick {
        args.extend(["-m".into(), "20".into(), "-H".into(), "Accept: application/vnd.github+json".into()]);
    } else {
        args.extend(["--speed-limit".into(), "1".into(), "--speed-time".into(), "30".into()]);
    }
    args.push(url.to_string());
    args
}

/// The outcome of a finished curl: its http code (0 when it never connected).
pub fn curl_outcome(code: i32, dest_exists: bool) -> Result<(), String> {
    if code == 200 && dest_exists {
        Ok(())
    } else if code == 200 {
        Err("no connection".into())
    } else {
        Err(http_failure(code))
    }
}

/// Downloads with the curl program, polling the file's size for progress (Updater.cpp's Linux path).
/// A missing curl program says so; the host's `progress` is called with -1 while the size is unknown.
pub fn curl_download(
    program: &str,
    url: &str,
    dest: &str,
    expected: i64,
    quick: bool,
    user_agent: &str,
    progress: &mut dyn FnMut(f32),
) -> crate::updater::DownloadResult {
    use crate::updater::DownloadResult as R;
    if let Some(parent) = std::path::Path::new(dest).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let _ = std::fs::remove_file(dest);
    let mut child = match std::process::Command::new(program)
        .args(curl_args(url, dest, quick, user_agent))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return R::Failed("the curl program is missing".into()),
    };
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if expected > 0 {
                    let got = std::fs::metadata(dest).map(|m| m.len() as i64).unwrap_or(0);
                    progress(crate::updater::download_progress(got, expected));
                } else {
                    progress(-1.0);
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            Err(_) => break,
        }
    }
    let mut out = String::new();
    if let Some(mut pipe) = child.stdout.take() {
        use std::io::Read;
        let _ = pipe.read_to_string(&mut out);
    }
    let code: i32 = out.trim().parse().unwrap_or(0);
    match curl_outcome(code, std::path::Path::new(dest).exists()) {
        Ok(()) => R::Ok,
        Err(why) => {
            let _ = std::fs::remove_file(dest);
            R::Failed(why)
        }
    }
}

/// The real `DownloadHost`: curl for the network, the filesystem for the files, `sha256sum`
/// (or `shasum -a 256`) for the hash. `program` is the curl binary's name or path.
#[derive(Clone, Debug)]
pub struct CurlHost {
    pub program: String,
    pub user_agent: String,
}

impl Default for CurlHost {
    fn default() -> Self {
        CurlHost { program: "curl".into(), user_agent: "LYNX-SHARE (update check)".into() }
    }
}

impl CurlHost {
    /// `sha256sum <path>` / `shasum -a 256 <path>`: the first word of the output.
    pub fn sha256_of(program: &str, args: &[&str], path: &str) -> Option<String> {
        let out = std::process::Command::new(program).args(args).arg(path).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let hash = text.split_whitespace().next()?;
        (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hash.to_lowercase())
    }
}

impl crate::updater::DownloadHost for CurlHost {
    fn fetch_text(&mut self, url: &str, quick: bool) -> Result<String, String> {
        use crate::updater::DownloadResult as R;
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dest = std::env::temp_dir().join(format!("lynx-fetch-{}-{n}.tmp", std::process::id()));
        let dest = dest.to_string_lossy().into_owned();
        match curl_download(&self.program, url, &dest, 0, quick, &self.user_agent, &mut |_| {}) {
            R::Ok => {
                let text = std::fs::read_to_string(&dest).unwrap_or_default();
                let _ = std::fs::remove_file(&dest);
                Ok(text)
            }
            R::Failed(f) => Err(f),
            R::Cancelled => Err(CANCELLED.into()),
        }
    }

    fn download(&mut self, request: &crate::updater::DownloadRequest, progress: &mut dyn FnMut(f32)) -> crate::updater::DownloadResult {
        curl_download(&self.program, &request.url, &request.dest, request.expected, request.quick, &self.user_agent, progress)
    }

    fn exists_file(&mut self, path: &str) -> bool {
        std::path::Path::new(path).is_file()
    }

    fn delete_file(&mut self, path: &str) -> bool {
        std::fs::remove_file(path).is_ok() || !std::path::Path::new(path).exists()
    }

    fn move_file(&mut self, from: &str, to: &str) -> bool {
        std::fs::remove_file(to).ok();
        std::fs::rename(from, to).is_ok()
    }

    fn sha256_file(&mut self, path: &str) -> Option<String> {
        Self::sha256_of("sha256sum", &[], path).or_else(|| Self::sha256_of("shasum", &["-a", "256"], path))
    }
}

fn retry_or_fail(job: &mut DownloadJob, why: &str) -> Vec<DownloadAction> {
    if job.attempts + 1 < MAX_ATTEMPTS {
        let delay = retry_delay(job.attempts);
        job.attempts += 1;
        job.state = DownloadState::Retrying;
        job.got = 0;
        job.progress = -1.0;
        vec![DownloadAction::Retry { delay_ms: delay, url: job.effective_url.clone() }]
    } else {
        job.state = DownloadState::Failed(why.to_string());
        vec![DownloadAction::Finished(DownloadOutcome::Failed(why.to_string()))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DownloadAction as A;

    fn job() -> DownloadJob {
        DownloadJob::new(DownloadRequest { url: "https://d/a.zip".into(), dest: "/d/a.zip".into(), expected: 100, quick: false })
    }

    #[test]
    fn a_download_reads_to_the_end_and_reports_progress() {
        let mut j = job();
        assert_eq!(step(&mut j, DownloadEvent::Started { now_ms: 1000 }), [A::DeleteFile("/d/a.zip".into()), A::Connect("https://d/a.zip".into())]);
        assert_eq!(j.state, DownloadState::Connecting);
        assert_eq!(step(&mut j, DownloadEvent::Connected { status: 200, location: None, total: 0, now_ms: 1100 }), [A::OpenFile("/d/a.zip".into()), A::Read]);
        assert_eq!(j.total, 100); // the request's expected size when the answer has none
        assert_eq!(step(&mut j, DownloadEvent::Bytes { count: 25, now_ms: 1200 }), [A::Progress(0.25), A::Read]);
        assert_eq!(step(&mut j, DownloadEvent::Bytes { count: 75, now_ms: 1300 })[0], A::Progress(1.0));
        assert_eq!(step(&mut j, DownloadEvent::EndOfStream), [A::Finished(DownloadOutcome::Ok)]);
        assert_eq!(j.state, DownloadState::Done);
        // nothing after the end
        assert!(step(&mut j, DownloadEvent::Bytes { count: 1, now_ms: 1400 }).is_empty());
        assert!(step(&mut j, DownloadEvent::EndOfStream).is_empty());
    }

    #[test]
    fn redirects_are_followed_up_to_a_limit() {
        let mut j = job();
        step(&mut j, DownloadEvent::Started { now_ms: 0 });
        for i in 0..MAX_REDIRECTS {
            let out = step(&mut j, DownloadEvent::Connected { status: 302, location: Some(format!("https://d/{i}")), total: 0, now_ms: 1 });
            assert_eq!(out, [A::FollowRedirect(format!("https://d/{i}"))]);
            assert_eq!(j.redirects, i + 1);
        }
        let out = step(&mut j, DownloadEvent::Connected { status: 302, location: Some("https://d/again".into()), total: 0, now_ms: 1 });
        assert_eq!(out, [A::Finished(DownloadOutcome::Failed("too many redirects".into()))]);
        assert_eq!(j.state, DownloadState::Failed("too many redirects".into()));
        // a redirect without a location is the status
        let mut j = job();
        step(&mut j, DownloadEvent::Started { now_ms: 0 });
        assert_eq!(
            step(&mut j, DownloadEvent::Connected { status: 302, location: None, total: 0, now_ms: 0 }),
            [A::Finished(DownloadOutcome::Failed("HTTP 302".into()))]
        );
    }

    #[test]
    fn a_bad_status_fails_with_its_code() {
        for (status, text) in [(404, "HTTP 404"), (500, "HTTP 500"), (0, "no connection")] {
            let mut j = job();
            step(&mut j, DownloadEvent::Started { now_ms: 0 });
            assert_eq!(
                step(&mut j, DownloadEvent::Connected { status, location: None, total: 0, now_ms: 0 }),
                [A::Finished(DownloadOutcome::Failed(text.into()))]
            );
        }
        assert_eq!(http_failure(0), "no connection");
        assert_eq!(http_failure(503), "HTTP 503");
    }

    #[test]
    fn a_stream_error_retries_twice_then_fails() {
        let mut j = job();
        step(&mut j, DownloadEvent::Started { now_ms: 0 });
        step(&mut j, DownloadEvent::Connected { status: 200, location: None, total: 0, now_ms: 0 });
        assert_eq!(
            step(&mut j, DownloadEvent::StreamError { message: "reset".into(), now_ms: 10 }),
            [A::Retry { delay_ms: 500, url: "https://d/a.zip".into() }]
        );
        assert_eq!(j.state, DownloadState::Retrying);
        assert_eq!(j.attempts, 1);
        // the retry connects again
        step(&mut j, DownloadEvent::Started { now_ms: 510 });
        assert_eq!(
            step(&mut j, DownloadEvent::StreamError { message: "reset".into(), now_ms: 520 }),
            [A::Retry { delay_ms: 1000, url: "https://d/a.zip".into() }]
        );
        step(&mut j, DownloadEvent::Started { now_ms: 1520 });
        assert_eq!(
            step(&mut j, DownloadEvent::StreamError { message: "reset".into(), now_ms: 1530 }),
            [A::Finished(DownloadOutcome::Failed("reset".into()))]
        );
        assert_eq!(j.state, DownloadState::Failed("reset".into()));
        assert_eq!(retry_delay(0), 500);
        assert_eq!(retry_delay(1), 1000);
    }

    #[test]
    fn a_stalled_download_retries_and_a_quick_one_times_out() {
        let mut j = job();
        step(&mut j, DownloadEvent::Started { now_ms: 0 });
        step(&mut j, DownloadEvent::Connected { status: 200, location: None, total: 0, now_ms: 0 });
        step(&mut j, DownloadEvent::Bytes { count: 10, now_ms: 1000 });
        assert!(step(&mut j, DownloadEvent::Tick { now_ms: 1000 + STALL_TIMEOUT_MS }).is_empty());
        assert_eq!(
            step(&mut j, DownloadEvent::Tick { now_ms: 1001 + STALL_TIMEOUT_MS }),
            [A::Retry { delay_ms: 500, url: "https://d/a.zip".into() }]
        );
        // a quick request (the release list) gives up while connecting
        let mut q = DownloadJob::new(DownloadRequest { quick: true, ..job().request });
        step(&mut q, DownloadEvent::Started { now_ms: 0 });
        assert!(step(&mut q, DownloadEvent::Tick { now_ms: QUICK_TIMEOUT_MS }).is_empty());
        assert_eq!(
            step(&mut q, DownloadEvent::Tick { now_ms: QUICK_TIMEOUT_MS + 1 }),
            [A::Finished(DownloadOutcome::Failed("no connection".into()))]
        );
    }

    struct FakeStream {
        chunks: std::collections::VecDeque<Result<Vec<u8>, String>>,
    }

    impl ByteStream for FakeStream {
        fn read_chunk(&mut self) -> Result<Vec<u8>, String> {
            self.chunks.pop_front().unwrap_or_else(|| Ok(Vec::new()))
        }
    }

    fn connected(status: i32, chunks: Vec<Result<Vec<u8>, String>>) -> ConnectedStream {
        ConnectedStream { status, location: None, total: 4, source: Box::new(FakeStream { chunks: chunks.into() }) }
    }

    fn temp_dest(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lynx-dl-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("a.zip").to_string_lossy().into_owned()
    }

    #[test]
    fn the_stream_runner_writes_the_body_and_follows_a_redirect() {
        let dest = temp_dest("redirect");
        let mut j = DownloadJob::new(DownloadRequest { url: "https://d/a.zip".into(), dest: dest.clone(), expected: 4, quick: false });
        let mut now = 0i64;
        let mut calls = 0;
        let out = run_download_stream(
            |url| {
                calls += 1;
                if calls == 1 {
                    Ok(ConnectedStream { status: 302, location: Some("https://d/final".into()), total: 0, source: Box::new(FakeStream { chunks: std::collections::VecDeque::new() }) })
                } else {
                    assert_eq!(url, "https://d/final");
                    Ok(connected(200, vec![Ok(b"ab".to_vec()), Ok(b"cd".to_vec())]))
                }
            },
            &mut j,
            &mut || {
                now += 10;
                now
            },
            &|| false,
        );
        assert_eq!(out, DownloadOutcome::Ok);
        assert_eq!(std::fs::read(&dest).unwrap(), b"abcd");
        assert_eq!(j.progress, 1.0);
        assert_eq!(j.redirects, 1);
        let _ = std::fs::remove_file(&dest);
    }

    #[test]
    fn the_stream_runner_retries_a_broken_stream_and_fails_a_bad_status() {
        let dest = temp_dest("retry");
        let mut j = DownloadJob::new(DownloadRequest { url: "u".into(), dest: dest.clone(), expected: 0, quick: false });
        let mut n = 0i64;
        let mut calls = 0;
        let out = run_download_stream(
            |_| {
                calls += 1;
                if calls == 1 {
                    Ok(connected(200, vec![Err("reset".into())]))
                } else {
                    Ok(connected(200, vec![Ok(b"ok".to_vec())]))
                }
            },
            &mut j,
            &mut || {
                n += 10;
                n
            },
            &|| false,
        );
        assert_eq!(out, DownloadOutcome::Ok);
        assert_eq!(std::fs::read(&dest).unwrap(), b"ok");
        assert_eq!(j.attempts, 1);
        // a bad status: failed, and no file left behind
        let dest2 = temp_dest("status");
        let mut j = DownloadJob::new(DownloadRequest { url: "u".into(), dest: dest2.clone(), expected: 0, quick: false });
        let out = run_download_stream(|_| Ok(connected(404, vec![])), &mut j, &mut || 0, &|| false);
        assert_eq!(out, DownloadOutcome::Failed("HTTP 404".into()));
        assert!(!std::path::Path::new(&dest2).exists());
    }

    #[test]
    fn the_stream_runner_stops_on_cancel() {
        let dest = temp_dest("cancel");
        let mut j = DownloadJob::new(DownloadRequest { url: "u".into(), dest: dest.clone(), expected: 0, quick: false });
        let reads = std::cell::Cell::new(0);
        // first read succeeds, then the flag is up: the runner cancels instead of reading on
        struct Counting(std::rc::Rc<std::cell::Cell<i32>>);
        impl ByteStream for Counting {
            fn read_chunk(&mut self) -> Result<Vec<u8>, String> {
                self.0.set(self.0.get() + 1);
                Ok(b"x".to_vec())
            }
        }
        let reads = std::rc::Rc::new(reads);
        let seen = reads.clone();
        let out = run_download_stream(
            move |_| Ok(ConnectedStream { status: 200, location: None, total: 0, source: Box::new(Counting(reads.clone())) }),
            &mut j,
            &mut || seen.get() as i64,
            &|| seen.get() >= 1,
        );
        assert_eq!(out, DownloadOutcome::Cancelled);
        assert!(!std::path::Path::new(&dest).exists());
    }

    #[test]
    fn the_curl_arguments_and_outcome_match_the_cpp_path() {
        assert_eq!(
            curl_args("https://d/a.zip", "/d/a.zip", false, "UA"),
            ["-sS", "-L", "--connect-timeout", "8", "-A", "UA", "-o", "/d/a.zip", "-w", "%{http_code}", "--speed-limit", "1", "--speed-time", "30", "https://d/a.zip"]
        );
        assert_eq!(
            curl_args("https://d/list", "/d/list", true, "UA"),
            ["-sS", "-L", "--connect-timeout", "8", "-A", "UA", "-o", "/d/list", "-w", "%{http_code}", "-m", "20", "-H", "Accept: application/vnd.github+json", "https://d/list"]
        );
        assert_eq!(curl_outcome(200, true), Ok(()));
        assert_eq!(curl_outcome(200, false), Err("no connection".into()));
        assert_eq!(curl_outcome(0, true), Err("no connection".into()));
        assert_eq!(curl_outcome(503, true), Err("HTTP 503".into()));
        // a missing curl program is named, not a panic
        use crate::updater::DownloadHost;
        let mut host = CurlHost { program: "/nonexistent/lynx-no-curl".into(), ..Default::default() };
        assert_eq!(host.fetch_text("https://d/x", true), Err("the curl program is missing".into()));
        assert_eq!(CurlHost::sha256_of("/nonexistent/lynx-no-sha", &[], "/x"), None);
    }

    #[test]
    fn cancel_deletes_the_file_and_ends() {
        let mut j = job();
        step(&mut j, DownloadEvent::Started { now_ms: 0 });
        step(&mut j, DownloadEvent::Connected { status: 200, location: None, total: 0, now_ms: 0 });
        assert_eq!(step(&mut j, DownloadEvent::Cancel), [A::DeleteFile("/d/a.zip".into()), A::Finished(DownloadOutcome::Cancelled)]);
        assert_eq!(j.state, DownloadState::Cancelled);
        assert!(step(&mut j, DownloadEvent::Bytes { count: 1, now_ms: 1 }).is_empty());
    }
}
