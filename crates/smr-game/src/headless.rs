//! `--headless`: run without showing a window, taking focus, opening sound, or touching
//! the player's settings and saves. Frames run at a fixed 1/60 s as fast as the machine can.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Fixed time step of each headless frame, in seconds.
pub const FRAME_TIME: f64 = 1.0 / 60.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cli {
    pub headless: bool,
    pub user_dir: Option<PathBuf>,
    /// `--shots 60,240,900 DIR`: sorted, unique frame numbers and target folder.
    pub shots: Option<(Vec<u32>, PathBuf)>,
    /// `--frames N`: explicit positive frame count.
    pub frames: Option<u32>,
    /// Whether an option that ends the run was given.
    pub has_end: bool,
}

impl Cli {
    /// Output file for `frame` under `--shots FRAMES DIR`, if this frame is requested.
    pub fn shot_path(&self, frame: u32) -> Option<PathBuf> {
        let (frames, dir) = self.shots.as_ref()?;
        frames.binary_search(&frame).ok().map(|_| dir.join(format!("f{frame:06}.png")))
    }

    /// Game-loop frame after which the run ends cleanly, if any.
    pub fn stop_frame(&self, args: &[String], has_screenshot: bool) -> Option<u32> {
        if args.iter().any(|a| a == "--window-shot") || crate::monkey::on() {
            return None;
        }
        let max_shot = self.shots.as_ref().and_then(|(f, _)| f.last().copied());
        if has_screenshot {
            let shot_frame = self.frames.unwrap_or(5);
            Some(max_shot.map_or(shot_frame, |m| shot_frame.max(m)))
        } else if let Some(n) = self.frames {
            Some(n)
        } else {
            max_shot
        }
    }

    /// True when `--shots` or `--frames` should skip the main menu and enter a game directly.
    pub fn starts_game(&self, args: &[String]) -> bool {
        (self.shots.is_some() || self.frames.is_some())
            && !["--main-menu-shot", "--menu-shot", "--script", "--monkey"].iter().any(|f| args.iter().any(|a| a == f))
    }
}

fn value<S: AsRef<str>>(args: &[S], index: usize) -> Option<&str> {
    args.get(index).map(AsRef::as_ref).filter(|s| !s.is_empty() && !s.starts_with("--"))
}

/// Parses `--headless`, `--user-dir`, `--shots`, `--frames` and checks that `--headless` has an end.
pub fn parse<S: AsRef<str>>(args: &[S]) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_ref();
        match arg {
            "--headless" => {
                cli.headless = true;
                i += 1;
            }
            "--user-dir" => {
                let dir = value(args, i + 1).ok_or_else(|| "--user-dir needs a folder".to_string())?;
                cli.user_dir = Some(PathBuf::from(dir));
                i += 2;
            }
            "--frames" => {
                let raw = value(args, i + 1).ok_or_else(|| "--frames needs a positive number".to_string())?;
                let n: u32 =
                    raw.parse().ok().filter(|&n| n > 0).ok_or_else(|| format!("--frames: expected a positive number, got '{raw}'"))?;
                cli.frames = Some(n);
                cli.has_end = true;
                i += 2;
            }
            "--shots" => {
                let spec = value(args, i + 1).ok_or_else(|| "--shots needs frame numbers and a folder".to_string())?;
                if spec.contains(':') {
                    // Legacy `--shots FRAME:NAME,...` used alongside `--screenshot`.
                    i += 2;
                } else {
                    let mut frames = Vec::new();
                    for part in spec.split(',') {
                        let n: u32 = part.parse().ok().filter(|&n| n > 0).ok_or_else(|| format!("--shots: bad frame number '{part}'"))?;
                        frames.push(n);
                    }
                    if frames.is_empty() {
                        return Err("--shots needs at least one frame number".into());
                    }
                    frames.sort_unstable();
                    frames.dedup();
                    let dir = value(args, i + 2).ok_or_else(|| "--shots needs a folder after the frame list".to_string())?;
                    cli.shots = Some((frames, PathBuf::from(dir)));
                    cli.has_end = true;
                    i += 3;
                }
            }
            "--scenarios" => {
                cli.has_end = true;
                i += 1;
            }
            "--dump-tex" => {
                if value(args, i + 1).is_some() && value(args, i + 2).is_some() {
                    cli.has_end = true;
                    i += 3;
                } else {
                    return Err("--dump-tex needs a texture name and output file".into());
                }
            }
            "--screenshot" | "--main-menu-shot" | "--menu-shot" | "--loading-shot" | "--window-shot" | "--script" => {
                if value(args, i + 1).is_some() {
                    cli.has_end = true;
                    i += 2;
                } else {
                    return Err(format!("{arg} needs a file path"));
                }
            }
            "--monkey" if cfg!(windows) => {
                if value(args, i + 1).is_some() {
                    cli.has_end = true;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            "--size" => {
                let raw = value(args, i + 1).ok_or_else(|| "--size needs WIDTHxHEIGHT".to_string())?;
                let ok = raw
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
                    .is_some_and(|(w, h)| w > 0 && h > 0);
                if !ok {
                    return Err(format!("--size: expected WIDTHxHEIGHT, got '{raw}'"));
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    if cli.headless && !cli.has_end {
        return Err(
            "--headless needs an end (--shots, --frames, --screenshot, --script, --main-menu-shot, --menu-shot, --loading-shot, --window-shot, --scenarios or --dump-tex)"
                .into(),
        );
    }
    Ok(cli)
}

static CLI: OnceLock<Cli> = OnceLock::new();
static TEMP_DIR: OnceLock<PathBuf> = OnceLock::new();
static FRAME: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicBool = AtomicBool::new(false);
static CLIPBOARD: Mutex<Option<String>> = Mutex::new(None);

/// Creates a unique temporary directory under `base` so concurrent headless runs never collide.
fn make_temp_dir(base: &std::path::Path) -> std::io::Result<PathBuf> {
    let pid = std::process::id();
    for attempt in 0u32..10_000 {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = base.join(format!("railroads-re-headless-{pid}-{nanos}-{attempt}"));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "could not create a unique temporary folder"))
}

/// Parses headless CLI options, disables sound before the audio context starts, and isolates the
/// user directory. Exits with code 2 on invalid arguments.
pub fn start() -> &'static Cli {
    CLI.get_or_init(|| {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let cli = match parse(&args) {
            Ok(cli) => cli,
            Err(msg) => {
                eprintln!("{msg}");
                std::process::exit(2);
            }
        };
        if cli.headless {
            quad_snd::voice::disable();
        }
        if let Some(dir) = &cli.user_dir {
            if let Err(e) = std::fs::create_dir_all(dir) {
                eprintln!("--user-dir {}: {e}", dir.display());
                std::process::exit(2);
            }
            smr_game::health::set_user_dir(dir.clone());
        } else if cli.headless {
            match make_temp_dir(&std::env::temp_dir()) {
                Ok(dir) => {
                    let _ = TEMP_DIR.set(dir.clone());
                    smr_game::health::set_user_dir(dir);
                }
                Err(e) => {
                    eprintln!("headless temp folder: {e}");
                    std::process::exit(2);
                }
            }
        }
        if let Some((_, dir)) = &cli.shots
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            eprintln!("--shots {}: {e}", dir.display());
            std::process::exit(2);
        }
        cli
    })
}

pub fn cli() -> &'static Cli {
    CLI.get().unwrap_or_else(|| start())
}

pub fn on() -> bool {
    CLI.get().is_some_and(|c| c.headless)
}

pub fn time() -> f64 {
    FRAME.load(Relaxed) as f64 * FRAME_TIME
}

pub fn step() {
    FRAME.fetch_add(1, Relaxed);
}

pub fn finish() {
    DONE.store(true, Relaxed);
}

pub fn finished() -> bool {
    DONE.load(Relaxed)
}

pub fn cleanup() {
    if let Some(dir) = TEMP_DIR.get() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

pub fn exit(code: i32) -> ! {
    if code == 0 {
        cleanup();
    }
    std::process::exit(code);
}

pub fn clipboard_get() -> Option<String> {
    CLIPBOARD.lock().ok().and_then(|c| c.clone())
}

pub fn clipboard_set(text: &str) {
    if let Ok(mut c) = CLIPBOARD.lock() {
        *c = Some(text.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_without_an_end_is_refused() {
        let err = parse(&["--headless"]).unwrap_err();
        assert!(err.contains("--headless") && err.contains("--shots") && err.contains("--frames"), "{err}");
        assert!(parse(&["--headless", "--demo", "--size", "1280x720"]).is_err());
        // Legacy --shots FRAME:NAME does not count as an end without --screenshot.
        assert!(parse(&["--headless", "--shots", "10:early"]).is_err());
    }

    #[test]
    fn headless_accepts_every_terminating_option() {
        for args in [
            &["--headless", "--frames", "30"][..],
            &["--headless", "--shots", "60,240,900", "/tmp/out"][..],
            &["--headless", "--screenshot", "/tmp/a.png"][..],
            &["--headless", "--screenshot", "/tmp/a.png", "--shots", "10:early,20:mid"][..],
            &["--headless", "--main-menu-shot", "/tmp/m.png"][..],
            &["--headless", "--menu-shot", "/tmp/n.png"][..],
            &["--headless", "--loading-shot", "/tmp/l.png"][..],
            &["--headless", "--window-shot", "/tmp/w.png"][..],
            &["--headless", "--script", "run.txt"][..],
            &["--headless", "--scenarios"][..],
            &["--headless", "--dump-tex", "foo.dds", "/tmp/foo.png"][..],
        ] {
            let cli = parse(args).unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert!(cli.headless && cli.has_end, "{args:?}");
        }
    }

    #[test]
    fn shots_frames_and_user_dir_are_parsed() {
        let cli = parse(&["--headless", "--user-dir", "/tmp/u", "--shots", "900,60,240,60", "/tmp/shots", "--size", "1920x1080"]).unwrap();
        assert_eq!(cli.user_dir, Some(PathBuf::from("/tmp/u")));
        assert_eq!(cli.shots, Some((vec![60, 240, 900], PathBuf::from("/tmp/shots"))));
        assert_eq!(cli.shot_path(60), Some(PathBuf::from("/tmp/shots/f000060.png")));
        assert_eq!(cli.shot_path(240), Some(PathBuf::from("/tmp/shots/f000240.png")));
        assert_eq!(cli.shot_path(900), Some(PathBuf::from("/tmp/shots/f000900.png")));
        assert_eq!(cli.shot_path(61), None);
        assert_eq!(cli.stop_frame(&[], false), Some(900));

        let with_frames = parse(&["--headless", "--frames", "120"]).unwrap();
        assert_eq!(with_frames.frames, Some(120));
        assert_eq!(with_frames.stop_frame(&[], false), Some(120));
        assert!(with_frames.starts_game(&[]));
        assert!(!with_frames.starts_game(&["--script".into(), "a.txt".into()]));
        assert!(!with_frames.starts_game(&["--main-menu-shot".into(), "a.png".into()]));
    }

    #[test]
    fn invalid_values_are_rejected() {
        for bad in [
            &["--frames", "0"][..],
            &["--frames", "abc"][..],
            &["--frames"][..],
            &["--shots", "0,60", "/tmp/out"][..],
            &["--shots", "60,abc", "/tmp/out"][..],
            &["--shots", "60"][..],
            &["--shots", "60", "--headless"][..],
            &["--user-dir"][..],
            &["--user-dir", "--headless"][..],
            &["--size", "0x600"][..],
            &["--size", "wide"][..],
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should fail");
        }
    }

    #[test]
    fn temp_dirs_are_unique() {
        let root = std::env::temp_dir().join(format!("smr-headless-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let a = make_temp_dir(&root).unwrap();
        let b = make_temp_dir(&root).unwrap();
        assert_ne!(a, b);
        assert!(a.is_dir() && b.is_dir());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
