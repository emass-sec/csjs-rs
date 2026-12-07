# s05-hidden-counters

**Question.** ReGameDLL's movement code keeps two function statics between calls that cannot be read: `rgStuckCheckTime`
(`pm_shared.cpp:1723`) and `iSkipStep` (`:173`). Can they be rebuilt from a format v2 recording alone, and does the rebuilt state
predict every recorded use? This decides whether replay in S2 can reproduce them (`docs/pmove-format.md`, "Hidden counters").

**Command.** `python3 -I experiments/s05-hidden-counters/check.py e2e/s05/out/<session>/pmove-v2.bin ...`
(recordings from `e2e/s05/scenario.sh` or `e2e/s05/run.sh`; they are private and gitignored). The script reads only query metadata
and prints counts, no game data.

**Model.**
- Stuck throttle: per player and side, the stored time is the `Sys_FloatTime` result of the last check that ran, rounded to
  `float`. A check runs when `stored >= time - 0.05` is false. Observed: a `PM_StuckTouch` query after the `Sys_FloatTime` query.
- Wading steps: one process-wide counter. 0 means silent and becomes 1; 1 and 2 play and count up; 3 plays and becomes 0. Observed:
  a `RandomLong(0, 1)` followed by a `pl_wade` sound (played), by no sound (skipped), or by anything else (not a wading step).

**Result (2026-12-07).**

| Recording | Stuck checks | Matched, time as `float` | Matched, time as `double` | Wading steps | Mismatches |
|---|---:|---:|---:|---:|---:|
| C1 `de_dust2` | 1,088 | 1,088 | 1,064 | 0 | 0 |
| C2 `de_nuke` | 0 | - | - | 0 | 0 |
| C3 `as_oilrig` | 0 | - | - | 0 | 0 |
| C4 `de_aztec` | 195 | 195 | 190 | 16 | 0 |
| run 5 `de_dust2` (browsers) | 0 | - | - | 0 | 0 |

The model predicts every recorded use. Rounding the time to `float` is required: keeping it as a double mispredicts 29 checks. The
first version of the wading detector read the step type from the water level before the call. That level is stale, because
`PM_CategorizePosition` recomputes it, so 7 of 18 steps came out wrong. Reading the type from the sound that follows fixed it.
