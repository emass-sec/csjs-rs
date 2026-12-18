// SPDX-License-Identifier: GPL-3.0-or-later
//! Time: the host clock that decides **when** a server frame runs, and the simulation clock that decides **how far**
//! it advances (S4 task 5c).
//!
//! Three kinds of time are kept apart, as in the C engine:
//! - **wall-clock time** comes from outside, from a [`Clock`] the host owns (a monotonic OS clock natively,
//!   `performance.now()` in a browser, a scripted clock in tests). The engine never reads a clock itself;
//! - **host time** (`host.realtime`): wall-clock time scaled by `sys_timescale` and accumulated. Transport timing
//!   (netchan `last_received`, timeouts, rate limits, the `SV_CheckCmdTimes` window) runs on it;
//! - **simulation time** (`sv.time`): advanced only by server frames, by each frame's length. The game, physics and
//!   movement see only this (as `globals->time` and `globals->frametime`).
//!
//! **The timestep is not fixed.** A dedicated Xash3D server runs a frame once at least `1 / (sys_ticrate + 1)`
//! seconds of host time have passed since the last one (`Host_Autosleep`, `host.c:661-735`, the dedicated branch),
//! and that frame's length is **the host time that actually passed**, clamped to `[MIN_FRAMETIME, MAX_FRAMETIME]`
//! (`Host_FilterTime`, `host.c:745-768`). With `sys_ticrate 100` frames are about 1/101 s apart: in the reference
//! call logs, 1,727 of 1,827 frame steps are within 1.5 µs of 1/101 s, 16 are zero-length settle frames at load, and
//! the rest are late (the longest 0.22 s), none early.
//! A host that feeds exactly 1/101 s per call gets the same frames as the C engine on an idle machine; a host that
//! falls behind gets one longer frame, as C does, never a burst of catch-up frames. With `sv_fps` set, the server
//! instead steps a fixed `1 / (sv_fps - 0.01)` as often as an accumulator allows (`SV_RunGameFrame`,
//! `sv_main.c:678-707`), which is the one fixed-step mode the engine has. Both are here.
//!
//! The constants are C `float`s compared with `double`s, so they are kept as the `f32` values widened.

/// `MIN_FRAMETIME` (`common/common.h:111`), `0.0001f`.
pub const MIN_FRAMETIME: f64 = 0.0001f32 as f64;
/// `MAX_FRAMETIME` (`common/common.h:110`), `0.25f`.
pub const MAX_FRAMETIME: f64 = 0.25f32 as f64;
/// `MIN_FPS` (`common/common.h:105`).
pub const MIN_FPS: f64 = 20.0f32 as f64;
/// `MAX_FPS_HARD` (`common/common.h:107`).
pub const MAX_FPS_HARD: f64 = 1000.0f32 as f64;

/// A source of wall-clock time in seconds, monotonic. Owned by the host, outside the simulation.
pub trait Clock {
    fn now(&mut self) -> f64;
}

/// A clock the caller moves by hand: tests, replays, and hosts that are themselves driven by a timer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ManualClock(pub f64);

impl ManualClock {
    pub fn advance(&mut self, dt: f64) {
        self.0 += dt;
    }
}

impl Clock for ManualClock {
    fn now(&mut self) -> f64 {
        self.0
    }
}

/// `bound(min, x, max)` as the C macro evaluates it: `x >= min ? (x < max ? x : max) : min`. A NaN gives `min`.
fn bound(min: f64, x: f64, max: f64) -> f64 {
    if x >= min {
        if x < max {
            x
        } else {
            max
        }
    } else {
        min
    }
}

/// The host loop's clock (`Host_Main`'s loop, `host.c:1435` and `1465-1470`, with `Host_FilterTime` and the
/// dedicated `Host_Autosleep`). Feed it wall-clock readings; it answers when a frame is due and how long it is.
#[derive(Clone, Debug, PartialEq)]
pub struct HostTimer {
    /// `sys_ticrate` (default 100, `host.c:195`).
    pub ticrate: f32,
    /// `sys_timescale` (default 1, `host.c:193`).
    pub timescale: f32,
    /// The last wall-clock reading (`host_oldtime`).
    last_wall: f64,
    /// `host.realtime`.
    realtime: f64,
    /// `Host_FilterTime`'s `static double oldtime`: host time at the last frame.
    oldtime: f64,
}

/// One host frame: the host time it ran at and the frame's length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostFrame {
    /// `host.realtime` after this frame's filter: the transport clock.
    pub realtime: f64,
    /// `host.frametime`: the length of this frame, which the simulation advances by (when `sv_fps` is 0).
    pub frametime: f64,
}

impl HostTimer {
    /// Starts at wall-clock reading `now`. Like `Host_Main` (`host_oldtime = Platform_DoubleTime() - 0.1`), the
    /// first reading after this one is treated as 0.1 s later than it is, so the first frame comes at once.
    pub fn new(now: f64, ticrate: f32) -> Self {
        HostTimer { ticrate, timescale: 1.0, last_wall: now - 0.1, realtime: 0.0, oldtime: 0.0 }
    }

    /// `host.realtime`.
    pub fn realtime(&self) -> f64 {
        self.realtime
    }

    /// One pass of the host loop at wall-clock reading `now` (`COM_Frame(newtime - host_oldtime)`): `Some` when a
    /// frame runs.
    pub fn poll(&mut self, now: f64) -> Option<HostFrame> {
        let elapsed = now - self.last_wall;
        self.last_wall = now;
        self.filter(elapsed)
    }

    /// `Host_FilterTime(time)` for a dedicated server.
    pub fn filter(&mut self, time: f64) -> Option<HostFrame> {
        let scale = f64::from(self.timescale);
        self.realtime += time * scale;
        let dt = self.realtime - self.oldtime;
        // Host_Autosleep: `Host_CalcFPS` is `sys_ticrate` for a dedicated server; 0 or less turns the limit off.
        let fps = f64::from(self.ticrate);
        if fps > 0.0 {
            let fps = bound(MIN_FPS, fps, MAX_FPS_HARD);
            let target = 1.0 / (fps + 1.0);
            if dt < target * scale {
                return None;
            }
        }
        let frametime = self.realtime - self.oldtime;
        self.oldtime = self.realtime;
        // `host_framerate` applies only to single player; a dedicated server always takes the clamped real time.
        Some(HostFrame { realtime: self.realtime, frametime: bound(MIN_FRAMETIME, frametime, MAX_FRAMETIME) })
    }

    /// The wall-clock time from `now` until the next frame is due, for a host that sleeps instead of polling (a
    /// timer in a browser, a native event loop). Advisory: the frame still runs only when [`poll`](Self::poll)
    /// says so.
    pub fn until_next(&self, now: f64) -> f64 {
        let fps = f64::from(self.ticrate);
        if fps <= 0.0 {
            return 0.0;
        }
        let scale = f64::from(self.timescale);
        let target = 1.0 / (bound(MIN_FPS, fps, MAX_FPS_HARD) + 1.0) * scale;
        let pending = self.realtime + (now - self.last_wall) * scale - self.oldtime;
        if scale > 0.0 {
            ((target - pending) / scale).max(0.0)
        } else {
            f64::INFINITY
        }
    }
}

/// The simulation clock's state (`sv.time`, `sv.frametime`, `sv.time_residual`) and its stepping rule.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SimClock {
    /// `sv.time`.
    pub time: f64,
    /// `sv.frametime`.
    pub frametime: f64,
    /// `sv.time_residual` (only with `sv_fps`).
    pub residual: f64,
}

impl SimClock {
    /// The step for `sv_fps`: `1.0 / (double)(sv_fps - 0.01f)` (the subtraction in `float`, "FP issues").
    pub fn fixed_step(sv_fps: f32) -> f64 {
        1.0 / f64::from(sv_fps - 0.01f32)
    }

    /// `Host_ServerFrame`'s start (`sv_main.c:760-765`): accumulate or take the host frame's length.
    pub fn begin(&mut self, sv_fps: f32, host_frametime: f64, simulating_or_loading: bool) {
        if sv_fps != 0.0 && simulating_or_loading {
            self.residual += host_frametime;
        }
        if sv_fps == 0.0 {
            self.frametime = host_frametime;
        }
    }

    /// How many physics steps `SV_RunGameFrame` takes now, and of what length, without taking them.
    pub fn steps(&self, sv_fps: f32) -> (u32, f64) {
        if sv_fps == 0.0 {
            return (1, self.frametime);
        }
        let step = Self::fixed_step(sv_fps);
        let mut r = self.residual;
        let mut n = 0u32;
        while r >= step && n < u32::MAX {
            r -= step;
            n += 1;
        }
        (n, step)
    }
}

/// `SV_CheckCmdTimes`'s clamp of `sv_fps` (`sv_main.c:253-260`), applied every frame before anything reads it.
pub fn clamp_sv_fps(sv_fps: f32) -> f32 {
    if sv_fps == 0.0 {
        0.0
    } else if f64::from(sv_fps) < MIN_FPS {
        MIN_FPS as f32
    } else if f64::from(sv_fps) > MAX_FPS_HARD {
        MAX_FPS_HARD as f32
    } else {
        sv_fps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_frame_runs_at_once_with_the_launch_offset() {
        let mut t = HostTimer::new(50.0, 100.0);
        let f = t.poll(50.0).expect("the first frame");
        // 50.0 - (50.0 - 0.1) in doubles: 0.1 to within the rounding of the subtraction, as in C.
        assert!((f.frametime - 0.1).abs() < 1e-12 && f.realtime == f.frametime);
    }

    #[test]
    fn frames_wait_for_one_over_ticrate_plus_one_and_take_the_real_elapsed_time() {
        let mut t = HostTimer::new(0.0, 100.0);
        t.poll(0.0).unwrap();
        // Polled every 1 ms: a frame only once 1/101 s has passed, and its length is what passed (0.010 s here, the
        // first poll at or past 0.0099).
        let mut frames = Vec::new();
        for k in 1..=50 {
            if let Some(f) = t.poll(f64::from(k) * 0.001) {
                frames.push(f.frametime);
            }
        }
        assert_eq!(frames.len(), 5);
        for f in frames {
            assert!((f - 0.010).abs() < 1e-12, "{f}");
        }
    }

    #[test]
    fn a_feed_just_past_one_over_101_gives_the_reference_cadence() {
        // The reference's busy loop polls until the target has passed, so its frames are 1/101 s plus a little.
        // A host that feeds exactly 1/101 s can land one rounding step short and skip a frame, which C would do too;
        // a nanosecond of slack never does.
        let mut t = HostTimer::new(0.0, 100.0);
        t.poll(0.0).unwrap();
        let (mut now, mut sim, step) = (0.0, 0.0, 1.0 / 101.0 + 1e-9);
        for _ in 0..1000 {
            now += step;
            sim += t.poll(now).expect("every call is a frame").frametime;
        }
        assert!((sim - 1000.0 * step).abs() < 1e-9);
    }

    #[test]
    fn an_exact_feed_of_one_over_101_can_fall_one_rounding_step_short() {
        let mut t = HostTimer::new(0.0, 100.0);
        t.poll(0.0).unwrap();
        let (mut now, mut frames) = (0.0, 0u32);
        for _ in 0..1000 {
            now += 1.0 / 101.0;
            frames += u32::from(t.poll(now).is_some());
        }
        // The skipped polls are carried, not lost: the next frame is longer.
        assert!(frames < 1000 && frames > 400, "{frames}");
    }

    #[test]
    fn a_late_host_gets_one_long_frame_clamped_not_a_burst() {
        let mut t = HostTimer::new(0.0, 100.0);
        t.poll(0.0).unwrap();
        assert!((t.poll(0.05).unwrap().frametime - 0.05).abs() < 1e-12);
        assert_eq!(t.poll(5.05).unwrap().frametime, MAX_FRAMETIME);
        assert_eq!(t.poll(5.0501), None);
        // Host time kept all of it: transport timing sees the real gap.
        assert!((t.realtime() - 5.1501).abs() < 1e-9);
    }

    #[test]
    fn ticrate_zero_runs_every_poll_and_timescale_scales_host_time() {
        let mut t = HostTimer::new(0.0, 0.0);
        t.poll(0.0).unwrap();
        assert_eq!(t.poll(0.00001).unwrap().frametime, MIN_FRAMETIME);
        let mut t = HostTimer::new(0.0, 100.0);
        t.timescale = 2.0;
        t.poll(0.0).unwrap();
        // The target is scaled with the time, so frames keep their wall-clock cadence; each is twice as long.
        assert!(t.poll(0.006).is_none());
        let f = t.poll(0.0100).unwrap();
        assert!((f.frametime - 0.0200).abs() < 1e-12);
    }

    #[test]
    fn until_next_points_at_the_frame() {
        let mut t = HostTimer::new(0.0, 100.0);
        t.poll(0.0).unwrap();
        let w = t.until_next(0.002);
        assert!((w - (1.0 / 101.0 - 0.002)).abs() < 1e-12);
        assert!(t.poll(0.002 + w + 1e-12).is_some());
    }

    #[test]
    fn sv_fps_steps_and_clamps() {
        assert_eq!(clamp_sv_fps(5.0), 20.0);
        assert_eq!(clamp_sv_fps(5000.0), 1000.0);
        assert_eq!(clamp_sv_fps(0.0), 0.0);
        let mut s = SimClock::default();
        s.begin(100.0, 0.025, true);
        let (n, step) = s.steps(100.0);
        assert_eq!(step, 1.0 / f64::from(100.0f32 - 0.01f32));
        assert_eq!(n, 2);
        s.begin(0.0, 0.0123, true);
        assert_eq!(s.steps(0.0), (1, 0.0123));
    }
}
