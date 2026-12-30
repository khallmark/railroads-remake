//! Classic and Extended share a release and one daily check.

use std::fs;
use std::io::{Read, Seek, Write};
use std::path::Path;
#[cfg(not(windows))]
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const HOST: &str = "api.github.com";
const LATEST: &str = "/repos/gluchy1/railroads-remake/releases/latest";
const RELEASES: &str = "https://github.com/gluchy1/railroads-remake/releases";
const AGENT: &str = "railroads-re";
const LIMIT: usize = 1024 * 1024;
const DAY: u64 = 24 * 60 * 60;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Next(u32),
    Stable,
}

fn number(s: &str) -> Option<u32> {
    if !s.bytes().all(|c| c.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    s.parse().ok()
}

fn version(tag: &str) -> Option<([u32; 3], Stage)> {
    let tag = tag.strip_prefix('v').unwrap_or(tag);
    let (base, stage) = match tag.split_once("-next.") {
        Some((base, n)) => (base, Stage::Next(number(n)?)),
        None => (tag, Stage::Stable),
    };
    let mut parts = base.split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        *n = number(parts.next()?)?;
    }
    parts.next().is_none().then_some((numbers, stage))
}

#[derive(Debug, PartialEq)]
struct Versions {
    classic: String,
    extended: Option<String>,
}

impl Versions {
    fn notice(&self, current: &str) -> Option<Arc<str>> {
        let installed = version(current)?;
        let tag = match installed.1 {
            Stage::Stable => &self.classic,
            Stage::Next(_) => self.extended.as_ref()?,
        };
        let latest = version(tag)?;
        if installed.1 == Stage::Stable && latest.1 != Stage::Stable {
            return None;
        }
        let label = tag.strip_prefix('v').unwrap_or(tag);
        (latest > installed).then(|| format!("Version {label} is available").into())
    }
}

// Only the first cell of the row written by draft-release.sh identifies Extended.
fn extended(body: &str) -> Option<String> {
    body.lines().find_map(|line| {
        let (cell, _) = line.trim_start().strip_prefix('|')?.split_once('|')?;
        let mut words = cell.split(',').next()?.split_whitespace();
        if words.next()? != "**Extended**" {
            return None;
        }
        let tag = words.next()?;
        version(tag)?;
        words.next().is_none().then(|| tag.to_owned())
    })
}

fn release(bytes: &[u8]) -> Option<Versions> {
    #[derive(serde::Deserialize)]
    struct Release {
        tag_name: String,
        body: Option<String>,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        prerelease: bool,
    }
    let r: Release = serde_json::from_slice(bytes).ok()?;
    if r.draft || r.prerelease || version(&r.tag_name)?.1 != Stage::Stable {
        return None;
    }
    Some(Versions { classic: r.tag_name, extended: r.body.as_deref().and_then(extended) })
}

#[cfg(not(windows))]
fn command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd
}

pub fn open_releases() {
    if crate::headless::on() {
        return;
    }
    let _ = std::thread::Builder::new().spawn(|| {
        #[cfg(windows)]
        windows::open(RELEASES);
        #[cfg(not(windows))]
        let _ = command(if cfg!(target_os = "macos") { "/usr/bin/open" } else { "/usr/bin/xdg-open" }).arg(RELEASES).status();
    });
}

#[derive(Default)]
struct Request {
    stopped: bool,
    #[cfg(not(windows))]
    curl: Option<Child>,
    notice: Option<Arc<str>>,
}

pub struct Check(Arc<Mutex<Request>>);

impl Check {
    pub fn start() -> Self {
        let check = Self(Arc::default());
        if crate::headless::on() {
            return check;
        }
        if let Some(tag) = std::env::var_os("SMR_LATEST") {
            if let Ok(tag) = tag.into_string() {
                check.0.lock().unwrap().notice = Versions { classic: tag.clone(), extended: Some(tag) }.notice(CURRENT);
            }
        } else if !*crate::pace::UNWATCHED {
            let request = check.0.clone();
            let _ = std::thread::Builder::new().spawn(move || {
                let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else { return };
                let versions = daily(&crate::save_dir(), now.as_secs(), || fetch(&request));
                request.lock().unwrap().notice = versions.and_then(|v| v.notice(CURRENT));
            });
        }
        check
    }

    pub fn notice(&self) -> Option<Arc<str>> {
        self.0.try_lock().ok()?.notice.clone()
    }
}

impl Drop for Check {
    fn drop(&mut self) {
        let mut request = self.0.lock().unwrap();
        request.stopped = true;
        #[cfg(not(windows))]
        if let Some(mut child) = request.curl.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(windows)]
use windows::fetch;

#[cfg(not(windows))]
fn fetch(request: &Mutex<Request>) -> Option<Versions> {
    // Keep the handle in the menu's reach while this thread drains the pipe.
    let stdout = {
        let mut request = request.lock().ok()?;
        if request.stopped {
            return None;
        }
        let child = command("/usr/bin/curl")
            .args(["--disable", "--silent", "--fail", "--max-time", "5", "--max-filesize", &LIMIT.to_string()])
            .args(["--location", "--max-redirs", "1", "--proto-redir", "=https"])
            .args(["--user-agent", AGENT, &format!("https://{HOST}{LATEST}")])
            .stdout(Stdio::piped())
            .spawn()
            .ok()?;
        request.curl.insert(child).stdout.take()?
    };
    let mut bytes = Vec::new();
    let read = stdout.take(LIMIT as u64 + 1).read_to_end(&mut bytes);
    let status = request.lock().ok()?.curl.take()?.wait().ok()?;
    if read.ok()? > LIMIT || !status.success() {
        return None;
    }
    release(&bytes)
}

#[cfg(windows)]
mod windows {
    use super::{AGENT, HOST, LATEST, LIMIT, Mutex, Request, Versions, release};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};

    type Http = *mut c_void;
    type Wide = *const u16;

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(agent: Wide, access: u32, proxy: Wide, bypass: Wide, flags: u32) -> Http;
        fn WinHttpSetTimeouts(h: Http, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
        fn WinHttpSetOption(h: Http, option: u32, value: *const u32, size: u32) -> i32;
        fn WinHttpConnect(session: Http, host: Wide, port: u16, reserved: u32) -> Http;
        fn WinHttpOpenRequest(conn: Http, verb: Wide, path: Wide, version: Wide, from: Wide, accept: *const Wide, flags: u32) -> Http;
        fn WinHttpSendRequest(h: Http, headers: Wide, len: u32, data: *const c_void, size: u32, total: u32, context: usize) -> i32;
        fn WinHttpReceiveResponse(h: Http, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(h: Http, query: u32, name: Wide, value: *mut u32, size: *mut u32, index: *mut u32) -> i32;
        fn WinHttpReadData(h: Http, data: *mut u8, len: u32, read: *mut u32) -> i32;
        fn WinHttpCloseHandle(h: Http) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(owner: isize, operation: Wide, file: Wide, args: Wide, dir: Wide, show: i32) -> isize;
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *const c_void, how: u32) -> i32;
        fn CoUninitialize();
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    pub(super) fn open(url: &str) {
        const OWN_THREAD_NO_DDE: u32 = 0x2 | 0x4;
        // SAFETY: a fresh thread for the shell handler, with a zero-terminated URL.
        unsafe {
            if CoInitializeEx(null(), OWN_THREAD_NO_DDE) >= 0 {
                ShellExecuteW(0, null(), wide(url).as_ptr(), null(), null(), 1);
                CoUninitialize();
            }
        }
    }

    struct Handle(Http);

    impl Handle {
        fn new(h: Http) -> Option<Self> {
            if h.is_null() { None } else { Some(Self(h)) }
        }

        fn set(&self, option: u32, value: u32) -> bool {
            // SAFETY: all options used here take one DWORD.
            unsafe { WinHttpSetOption(self.0, option, &value, 4) != 0 }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: each handle has one owner and outlives its children.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    pub(super) fn fetch(state: &Mutex<Request>) -> Option<Versions> {
        const AUTOMATIC_PROXY: u32 = 4;
        const SECURE: u32 = 0x0080_0000;
        const REDIRECT_POLICY: u32 = 88;
        const DISALLOW_HTTPS_TO_HTTP: u32 = 1;
        const MAX_REDIRECTS: u32 = 89;
        const DISABLE_FEATURE: u32 = 63;
        const COOKIES_AND_AUTH: u32 = 1 | 4;
        const NUMERIC_STATUS: u32 = 0x2000_0000 | 19;
        let start = Instant::now();
        let stopped = || start.elapsed() >= Duration::from_secs(5) || state.lock().unwrap().stopped;
        let [agent, host, path] = [AGENT, HOST, LATEST].map(wide);
        // SAFETY: synchronous calls, zero-terminated strings and live parent handles.
        // The status buffer is one DWORD and each read fits in the supplied slice.
        unsafe {
            let session = Handle::new(WinHttpOpen(agent.as_ptr(), AUTOMATIC_PROXY, null(), null(), 0))?;
            if WinHttpSetTimeouts(session.0, 2000, 2000, 2000, 3000) == 0
                || !session.set(REDIRECT_POLICY, DISALLOW_HTTPS_TO_HTTP)
                || !session.set(MAX_REDIRECTS, 1)
            {
                return None;
            }
            let conn = Handle::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
            let req = Handle::new(WinHttpOpenRequest(conn.0, null(), path.as_ptr(), null(), null(), null(), SECURE))?;
            if !req.set(DISABLE_FEATURE, COOKIES_AND_AUTH)
                || stopped()
                || WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0) == 0
                || stopped()
                || WinHttpReceiveResponse(req.0, null_mut()) == 0
            {
                return None;
            }
            let (mut status, mut size) = (0, 4);
            if WinHttpQueryHeaders(req.0, NUMERIC_STATUS, null(), &mut status, &mut size, null_mut()) == 0 || status != 200 {
                return None;
            }
            let mut bytes = Vec::new();
            let mut buf = [0; 8192];
            while !stopped() {
                let mut n = 0;
                let len = buf.len().min(LIMIT + 1 - bytes.len());
                if WinHttpReadData(req.0, buf.as_mut_ptr(), len as u32, &mut n) == 0 || bytes.len() + n as usize > LIMIT {
                    return None;
                }
                if n == 0 {
                    return release(&bytes);
                }
                bytes.extend_from_slice(&buf[..n as usize]);
            }
            None
        }
    }
}

fn daily(dir: &Path, now: u64, check: impl FnOnce() -> Option<Versions>) -> Option<Versions> {
    fs::create_dir_all(dir).ok()?;
    let mut file = fs::File::options().read(true).write(true).create(true).truncate(false).open(dir.join("version-check")).ok()?;
    file.try_lock().ok()?;
    let mut saved = String::new();
    file.read_to_string(&mut saved).ok()?;
    let mut lines = saved.lines();
    if let Some(last) = lines.next().and_then(|s| s.parse().ok())
        && now.saturating_sub(last) < DAY
    {
        return Some(Versions { classic: lines.next()?.to_owned(), extended: lines.next().map(str::to_owned) });
    }
    // Record the attempt first, even if it times out or the game closes.
    file.rewind().ok()?;
    file.set_len(0).ok()?;
    writeln!(file, "{now}").ok()?;
    let versions = check()?;
    writeln!(file, "{}", versions.classic).ok()?;
    if let Some(tag) = &versions.extended {
        writeln!(file, "{tag}").ok()?;
    }
    Some(versions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number_with_stable_last() {
        assert!(version("v0.1.10").unwrap() > version("0.1.9").unwrap());
        assert!(version("0.2.0").unwrap() > version("0.1.99").unwrap());
        let order = ["0.1.99", "0.2.0-next.5", "0.2.0-next.6", "0.2.0-next.10", "0.2.0", "0.2.1-next.1"];
        assert!(order.map(|s| version(s).unwrap()).is_sorted_by(|a, b| a < b));
        for bad in ["", "v1.2", "0.1.2.3", "0.2.0-next.", "0.2.0-next.+1", "0.2.0-beta.1", "0.+1.2", "0.1.02"] {
            assert!(version(bad).is_none());
        }
    }

    #[test]
    fn only_a_stable_release_tag_counts() {
        let v = release(br#"{"name":"v1.2.3","tag_name":"v0.1.5"}"#).unwrap();
        assert_eq!(v.notice("0.1.4").as_deref(), Some("Version 0.1.5 is available"));
        assert_eq!(v.notice("0.1.5"), None);
        assert_eq!(v.notice("0.1.6"), None);
        assert_eq!(v.notice("0.1.0-next.1"), None);
        for bad in [
            "not JSON",
            r#"{"message":"API rate limit exceeded"}"#,
            r#"{"tag_name":42}"#,
            r#"{"tag_name":"v0.2.0-next.5"}"#,
            r#"{"tag_name":"v1.2.3","draft":true}"#,
            r#"{"tag_name":"v1.2.3","prerelease":true}"#,
        ] {
            assert_eq!(release(bad.as_bytes()), None);
        }
    }

    #[test]
    fn the_same_answer_has_a_version_for_each_edition() {
        for end in ["\n", "\r\n"] {
            let body = [
                "Changes since **Extended** 0.2.0-next.99",
                "| **Classic** 0.1.5 | [Download](classic) |",
                "| **Extended** 0.2.0-next.6, experimental | [Download](windows) | [Download](mac) |",
                "Source code: [Extended](tree/v0.2.0-next.9)",
            ]
            .join(end);
            let answer = serde_json::json!({"tag_name": "v0.1.5", "body": body});
            let v = release(answer.to_string().as_bytes()).unwrap();
            assert_eq!(v.notice("0.1.4").as_deref(), Some("Version 0.1.5 is available"));
            assert_eq!(v.notice("0.2.0-next.5").as_deref(), Some("Version 0.2.0-next.6 is available"));
            assert_eq!(v.notice("0.2.0-next.6"), None);
            assert_eq!(v.notice("0.2.0-next.10"), None);
        }
        let stable = release(br#"{"tag_name":"v0.1.5","body":"| **Extended** 0.2.0 | [Download](url) |"}"#).unwrap();
        assert_eq!(stable.notice("0.2.0-next.6").as_deref(), Some("Version 0.2.0 is available"));
    }

    #[test]
    fn extended_never_uses_the_classic_tag_or_prose() {
        for body in [None, Some("**Extended** 0.3.0"), Some("| **Classic** 0.3.0 |"), Some("| **Extended** 0.3.0-next.bad |")] {
            let answer = serde_json::json!({"tag_name": "v1.0.0", "body": body});
            let v = release(answer.to_string().as_bytes()).unwrap();
            assert_eq!(v.notice("0.2.0-next.5"), None);
            assert!(v.notice("0.1.5").is_some());
        }
    }

    #[test]
    fn even_a_failed_check_counts_for_a_day() {
        let dir = std::env::temp_dir().join(format!("smr-updates-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let skip = || panic!("too soon");
        assert_eq!(daily(&dir, 10, || None), None);
        assert_eq!(daily(&dir, 10 + DAY - 1, skip), None);
        assert_eq!(daily(&dir, 9, skip), None);
        let fetch = || Some(Versions { classic: "v0.1.6".into(), extended: Some("0.2.0-next.6".into()) });
        assert_eq!(daily(&dir, 10 + DAY, fetch), fetch());
        assert_eq!(daily(&dir, 11 + DAY, skip), fetch());
        assert_eq!(daily(&dir, 10 + 2 * DAY, || None), None);
        assert_eq!(daily(&dir, 11 + 2 * DAY, skip), None);
        fs::remove_dir_all(dir).unwrap();
    }
}
