//! The small readout uses elapsed time over one second. The detail view
//! keeps spikes in the frame interval trace even when averages hide them.
use crate::ui;
use macroquad::prelude::*;
use std::collections::VecDeque;

#[cfg(all(target_os = "ios", not(target_abi = "sim")))]
mod display {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    // Metal calls this from a presentation thread. Keep callbacks free of
    // UI work and bound the queue even when no game is being drawn.
    static TIMES: Mutex<VecDeque<f64>> = Mutex::new(VecDeque::new());
    #[unsafe(no_mangle)]
    extern "C" fn ipad_presented(seconds: f64) {
        if seconds > 0.
            && let Ok(mut q) = TIMES.lock()
        {
            if q.len() == 32 {
                q.pop_front();
            }
            q.push_back(seconds);
        }
    }

    pub fn drain(mut consume: impl FnMut(f64)) {
        if let Ok(mut q) = TIMES.lock() {
            for time in q.drain(..) {
                consume(time);
            }
        }
    }
}

#[derive(Default)]
pub struct Meter {
    pub expanded: bool,
    history: VecDeque<f32>,
    span: f32,
    since: f32,
    values: Stats,
    #[cfg(all(target_os = "ios", not(target_abi = "sim")))]
    previous: f64,
}

#[derive(Default)]
struct Stats {
    fps: f32,
    average: f32,
    low: f32,
    p99: f32,
    worst: f32,
    slow: usize,
}

fn rate(frames: impl Iterator<Item = f32>, window: f32) -> f32 {
    let (mut elapsed, mut count) = (0., 0);
    for ms in frames {
        elapsed += ms;
        count += 1;
        if elapsed >= window {
            break;
        }
    }
    if elapsed == 0. { 0. } else { count as f32 * 1000. / elapsed }
}

impl Meter {
    fn push(&mut self, ms: f32) {
        if !ms.is_finite() || ms <= 0. {
            return;
        }
        // A suspended app has no continuous timeline.
        if ms > 5000. {
            self.history.clear();
            self.span = 0.;
            self.since = 0.;
            self.values = Stats::default();
            return;
        }
        self.history.push_back(ms);
        self.span += ms;
        self.since += ms;
        while self.history.front().is_some_and(|dt| self.span - *dt >= 10_000. || self.history.len() > 4096) {
            self.span -= self.history.pop_front().unwrap();
        }
        if self.since >= 200. {
            self.since = 0.;
            self.values.fps = rate(self.history.iter().rev().copied(), 1000.);
            if self.expanded {
                let mut sorted: Vec<_> = self.history.iter().copied().collect();
                sorted.sort_unstable_by(f32::total_cmp);
                let n = sorted.len();
                self.values.average = n as f32 * 1000. / self.span;
                self.values.low = rate(sorted.iter().rev().copied().take(n.div_ceil(100)), f32::INFINITY);
                self.values.p99 = sorted[(99 * n).div_ceil(100) - 1];
                self.values.worst = sorted[n - 1];
                self.values.slow = sorted.iter().filter(|&&x| x > 12.).count();
            }
        }
    }

    pub fn tick(&mut self, ready: bool) {
        #[cfg(all(target_os = "ios", not(target_abi = "sim")))]
        if smr_game::native_metal() {
            display::drain(|now| {
                if now > self.previous {
                    if ready && self.previous > 0. {
                        self.push(((now - self.previous) * 1000.) as f32);
                    }
                    self.previous = if ready { now } else { 0. };
                }
            });
            return;
        }
        if ready {
            self.push(crate::pace::get_frame_time() * 1000.);
        }
    }

    pub fn toggle(&mut self) {
        self.expanded = !self.expanded;
        self.since = 200.;
    }
    pub fn fps(&self) -> f32 {
        self.values.fps
    }

    pub fn bounds(&self) -> Rect {
        let (w, h) = if self.expanded { (376., 182.) } else { (112., 36.) };
        let k = ((screen_width() - 16.) / w).min((screen_height() - 16.) / h).clamp(0.1, 1.);
        Rect::new(screen_width() - w * k - 8., screen_height() - h * k - 8., w * k, h * k)
    }

    pub fn draw(&self) {
        let rect = self.bounds();
        let Rect { x, y, w, h } = rect;
        let mint = Color::from_hex(0x66edc6);
        let pale = Color::from_hex(0xb5cad4);
        let amber = Color::from_hex(0xffcb77);
        let red = Color::from_hex(0xff806e);
        draw_rectangle(x, y, w, h, Color::new(0.025, 0.067, 0.10, 0.92));
        let k = w / if self.expanded { 376. } else { 112. };
        let text = |s: &str, dx: f32, dy: f32, size: f32, c| ui::text(s, x + dx * k, y + dy * k, size * k, c);
        let bar = |dx: f32, dy: f32, dw: f32, dh: f32, c| draw_rectangle(x + dx * k, y + dy * k, dw * k, dh * k, c);
        let v = &self.values;
        let fps = if v.fps == 0. { "--".into() } else { format!("{:.1}", v.fps) };
        if !self.expanded {
            text(&fps, 8., 24., 17., WHITE);
            text("FPS", 59., 23., 13., pale);
            for (i, h) in [6., 13., 9.].into_iter().enumerate() {
                bar(89. + i as f32 * 5., 24. - h, 3., h, mint);
            }
            return;
        }
        let presented = cfg!(all(target_os = "ios", not(target_abi = "sim"))) && smr_game::native_metal();
        text(&fps, 12., 31., 26., mint);
        text("FPS", 88., 29., 14., pale);
        text(if presented { "PRESENTED" } else { "GAME LOOP" }, 136., 28., 13., pale);
        text(&format!("{:.1} s", self.span.min(10000.) * 0.001), 286., 28., 14., WHITE);
        bar(350., 22., 13., 2., pale);
        for (i, (name, value)) in [
            ("AVG FPS", format!("{:.1}", v.average)),
            ("1% LOW", format!("{:.1}", v.low)),
            ("P99 MS", format!("{:.2}", v.p99)),
            ("MAX MS", format!("{:.2}", v.worst)),
            (">12 MS", v.slow.to_string()),
        ]
        .iter()
        .enumerate()
        {
            let x = 13. + 72. * i as f32;
            text(name, x, 54., 12., pale);
            text(value, x, 74., 17., WHITE);
        }
        let bottom = 157.;
        bar(13., 84., 304., 73., Color::from_hex(0x05121b));
        for (ms, label) in [(25., "25.00"), (1000. / 60., "16.67"), (1000. / 120., "8.33")] {
            let top = bottom - ms * 2.1;
            bar(13., top, 304., 1., Color::from_hex(0x335364));
            text(label, 324., top + 4., 12., pale);
        }
        // Equal time per horizontal pixel. Retain the worst interval in
        // each column instead of smoothing out individual hitches.
        let mut peaks = [0.0f32; 304];
        let mut age = 0.;
        for &ms in self.history.iter().rev() {
            let bin = (age * 304. / 3000.) as usize;
            if bin >= peaks.len() {
                break;
            }
            peaks[bin] = peaks[bin].max(ms);
            age += ms;
        }
        for (i, ms) in peaks.into_iter().enumerate() {
            if ms <= 0. {
                continue;
            }
            let height = (ms * 2.1).min(73.);
            bar(
                316. - i as f32,
                bottom - height,
                1.,
                height,
                if ms > 16.7 {
                    red
                } else if ms > 8.4 {
                    amber
                } else {
                    mint
                },
            );
        }
        text("-3 s", 13., 173., 12., pale);
        text("FRAME TIME  /  ms", 129., 173., 12., pale);
        text("NOW", 284., 173., 12., pale);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn count_frames_over_elapsed_time() {
        let mut m = Meter { expanded: true, ..Default::default() };
        for _ in 0..8 {
            m.push(10.);
            m.push(15.);
        }
        assert_eq!(m.fps(), 80.);
        assert_eq!(m.values.low, 1000. / 15.);
        assert_eq!(m.values.slow, 8);
    }
    #[test]
    fn one_hitch_survives_until_it_leaves_the_window() {
        let mut m = Meter::default();
        m.toggle();
        m.push(50.);
        for _ in 0..99 {
            m.push(10.);
        }
        m.since = 200.;
        m.push(10.);
        assert_eq!(m.values.worst, 50.);
        assert_eq!(m.values.p99, 10.);
        assert_eq!(m.values.low, 1000. / 30.);
        for _ in 0..1000 {
            m.push(10.);
        }
        assert_eq!(m.values.worst, 10.);
        assert_eq!(m.fps(), 100.);
        m.push(6000.);
        m.push(f32::NAN);
        assert!(m.history.is_empty());
    }
}
