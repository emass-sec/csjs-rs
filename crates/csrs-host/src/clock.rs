// SPDX-License-Identifier: GPL-3.0-or-later
//! The host's wall clock: monotonic seconds since the host started (`Platform_DoubleTime`, a monotonic clock).

use std::time::Instant;

use csrs_engine::time::Clock;

#[derive(Clone, Copy, Debug)]
pub struct MonotonicClock(Instant);

impl Default for MonotonicClock {
    fn default() -> Self {
        MonotonicClock(Instant::now())
    }
}

impl Clock for MonotonicClock {
    fn now(&mut self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
}
