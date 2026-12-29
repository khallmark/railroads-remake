//! `--profile`: where a frame's time goes, stage by stage: the program's own work and the card's.
//! On Windows neither waits for the other and what other programs take does not count; elsewhere
//! every stage waits for the card and both are one number. Frames that take long are told as they
//! come, and the stages of the loading before.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use macroquad::prelude::*;

#[derive(Default)]
struct Stage {
    name: &'static str,
    /// Own work and the card's of every frame, in ms.
    all: Vec<[f64; 2]>,
    /// Parts and triangles drawn in all of them.
    drawn: [usize; 2],
}

impl Stage {
    fn add(&mut self, frame: usize, what: usize, ms: f64) {
        if frame >= FIRST {
            let at = frame - FIRST;
            self.all.resize(self.all.len().max(at + 1), [0.0; 2]);
            self.all[at][what] += ms;
        }
    }
}

struct Marks {
    last: f64,
    stages: Vec<Stage>,
    frame: usize,
    /// Own work of every stage of the frame in hand.
    now: Vec<(&'static str, f64)>,
    /// A game has been loaded and its first frame is not over.
    fresh: bool,
}

thread_local!(static MARKS: RefCell<Option<Marks>> = const { RefCell::new(None) });

/// The first frames load everything.
const FIRST: usize = 60;

/// Measuring begins, or goes on with another game.
pub fn start() {
    MARKS.with(|m| {
        let mut m = m.borrow_mut();
        let m = m.get_or_insert_with(|| Marks { last: 0.0, stages: Vec::new(), frame: 0, now: Vec::new(), fresh: true });
        m.now.clear();
        (m.last, m.fresh) = (clock::own(), true);
    });
}

/// Time the program has worked on its main thread, in ms; on Windows without what other programs take.
pub fn own() -> f64 {
    clock::own()
}

/// Stage `n` of the loading begins: how long did the one before take?
pub fn loading(n: usize) {
    thread_local!(static SINCE: Cell<Option<(usize, Instant, f64)>> = const { Cell::new(None) });
    if std::env::args().any(|a| a == "--profile") {
        let now = (n, Instant::now(), clock::own());
        if let Some((before, t, own)) = SINCE.replace((n < 9).then_some(now)) {
            eprintln!("loading {before}: {:.0?}, own {:.0} ms", now.1 - t, now.2 - own);
        }
    }
}

/// The stage `name` ends here.
pub fn mark(name: &'static str) {
    MARKS.with(|m| {
        let mut m = m.borrow_mut();
        let Some(m) = m.as_mut() else { return };
        // SAFETY: render thread.
        unsafe { get_internal_gl().flush() };
        let k = m.stages.iter().position(|s| s.name == name).unwrap_or_else(|| {
            m.stages.push(Stage { name, ..Default::default() });
            m.stages.len() - 1
        });
        clock::card(k, m.frame, |k, frame, ms| m.stages[k].add(frame, 1, ms));
        let ms = clock::own() - m.last;
        m.last += ms;
        m.stages[k].add(m.frame, 0, ms);
        let drawn = smr_game::direct::drawn();
        if m.frame >= FIRST {
            (0..2).for_each(|i| m.stages[k].drawn[i] += drawn[i]);
            m.now.push((name, ms));
        }
        if name == "next" {
            let all: f64 = m.now.iter().map(|s| s.1).sum();
            if all > 25.0 {
                let long: Vec<String> = m.now.iter().filter(|s| s.1 > all * 0.15).map(|s| format!("{} {:.0}", s.0, s.1)).collect();
                eprintln!("slow frame {}: {all:.0} ms ({})", m.frame, long.join(", "));
            }
            m.now.clear();
            if std::mem::take(&mut m.fresh) {
                loading(9);
            }
            m.frame += 1;
        }
    });
}

/// The table, for the end of a run: of every stage and of whole frames the average, the middle one
/// (other programs at work show the least in it), what one in a hundred takes and the worst; then the
/// parts drawn in a frame and their thousands of triangles (without the windows').
pub fn table() -> Option<String> {
    MARKS.with(|m| {
        let m = m.borrow();
        let m = m.as_ref()?;
        let n = m.stages.iter().map(|s| s.all.len()).max().filter(|n| *n > 0)?;
        let mut out = format!(
            "{:<12}{:>8}{:>8}{:>8}{:>8}   {:>8}{:>8}{:>8}{:>8}   {:>8}{:>8}\n",
            "", "own", "middle", "1%", "worst", "card", "middle", "1%", "worst", "parts", "triang."
        );
        let mut line = |name: &str, all: &dyn Fn(usize) -> [f64; 2], drawn: [usize; 2]| {
            out += &format!("{name:<12}");
            for k in 0..2 {
                let mut of: Vec<f64> = (0..n).map(|f| all(f)[k]).collect();
                of.sort_by(f64::total_cmp);
                out += &format!(
                    "{:>8.2}{:>8.2}{:>8.1}{:>8.1}   ",
                    of.iter().sum::<f64>() / n as f64,
                    of[n / 2],
                    of[(n * 99 / 100).min(n - 1)],
                    of[n - 1]
                );
            }
            let [parts, triangles] = drawn.map(|d| d as f64 / n as f64);
            out += &format!("{parts:>8.0}{:>8.1}\n", triangles / 1000.0);
        };
        let of = |s: &Stage, f: usize| s.all.get(f).copied().unwrap_or_default();
        for s in &m.stages {
            line(s.name, &|f| of(s, f), s.drawn);
        }
        let sum = |i: usize| m.stages.iter().map(|s| s.drawn[i]).sum();
        line("frame", &|f| m.stages.iter().map(|s| of(s, f)).fold([0.0; 2], |a, b| [a[0] + b[0], a[1] + b[1]]), [sum(0), sum(1)]);
        Some(out)
    })
}

#[cfg(windows)]
mod clock {
    use macroquad::miniquad::gl::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::sync::LazyLock;
    use std::time::Instant;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
        fn GetCurrentThread() -> isize;
    }

    fn cycles() -> f64 {
        let mut c = 0;
        // SAFETY: writes the one number.
        unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
        c as f64
    }

    /// Cycles in a millisecond: the best of some short ones, as others may take the processor.
    static PER_MS: LazyLock<f64> = LazyLock::new(|| {
        let one = |_| {
            let (t, c) = (Instant::now(), cycles());
            while t.elapsed().as_micros() < 1000 {}
            (cycles() - c) / (t.elapsed().as_secs_f64() * 1000.0)
        };
        (0..20).map(one).fold(1.0, f64::max)
    });

    /// Time this thread has worked, in ms.
    pub fn own() -> f64 {
        cycles() / *PER_MS
    }

    thread_local! {
        /// Questions asked of the card and not answered yet: stage, frame.
        static ASKED: RefCell<VecDeque<(u32, usize, usize)>> = const { RefCell::new(VecDeque::new()) };
    }

    /// The card's work of stage `k` ends here; `tell` gets what it has done of those before.
    pub fn card(k: usize, frame: usize, mut tell: impl FnMut(usize, usize, f64)) {
        ASKED.with_borrow_mut(|asked| {
            // SAFETY: plain timer questions on the render thread
            unsafe {
                if let Some(last) = asked.back_mut() {
                    glEndQuery(GL_TIME_ELAPSED);
                    (last.1, last.2) = (k, frame);
                }
                while asked.len() > 1 {
                    let (id, k, frame) = asked[0];
                    let mut ready = 0;
                    glGetQueryObjectiv(id, GL_QUERY_RESULT_AVAILABLE, &mut ready);
                    if ready == 0 {
                        break;
                    }
                    let mut ns = 0;
                    glGetQueryObjectui64v(id, GL_QUERY_RESULT, &mut ns);
                    glDeleteQueries(1, &id);
                    asked.pop_front();
                    tell(k, frame, ns as f64 / 1e6);
                }
                let mut id = 0;
                glGenQueries(1, &mut id);
                glBeginQuery(GL_TIME_ELAPSED, id);
                asked.push_back((id, 0, 0));
            }
        });
    }
}

#[cfg(not(windows))]
mod clock {
    use std::sync::LazyLock;
    use std::time::Instant;

    pub fn own() -> f64 {
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        START.elapsed().as_secs_f64() * 1000.0
    }

    pub fn card(_: usize, _: usize, _: impl FnMut(usize, usize, f64)) {
        // SAFETY: render thread.
        #[cfg(not(target_vendor = "apple"))]
        unsafe {
            macroquad::miniquad::gl::glFinish()
        };
    }
}
