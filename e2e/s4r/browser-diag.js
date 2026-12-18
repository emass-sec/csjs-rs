// SPDX-License-Identifier: GPL-3.0-or-later
// PT phase 2 movement anomaly: a passive browser-side probe (docs/playtest-pt2.md, "Movement anomaly").
// Paste it into the game tab's DevTools console (F12, Console) once the game has loaded, in each session browser.
// It only listens: it changes nothing in the page or the client, and it costs one rAF callback and one listener.
// Lines start with [diag] and go to the console, which scripts/play-browser.sh keeps in private/play-logs/:
//   movement spike  a mouse event under pointer lock whose movementX or movementY is over a quarter of the window
//                   (the suspected Chromium re-centring spike: about half the window), with the window size and scale
//   long frame      two animation frames more than 40 ms apart (a rendering stall: the next client command is long)
//   long task       a main-thread task of 50 ms or more (the browser's own report, where supported)
//   pointer lock    on and off, so spikes can be placed against lock changes
//   mark            your own marks, with the browser's exact time: F8 at a forward jump ("mark forward"), F9 at a
//                   turning jump ("mark turn"). Listened to only: the keys still reach the game (no binding for
//                   them was found in the client's configuration files).
// scripts/movelog-report.py --browser <log> matches the spikes to the server's yaw jumps.
(() => {
  if (window.__csrsDiag) { console.log('[diag] already on'); return; }
  window.__csrsDiag = true;
  const now = () => performance.now().toFixed(1);
  const limit = () => Math.max(150, window.innerWidth / 4);
  let events = 0;
  document.addEventListener('mousemove', (e) => {
    if (!document.pointerLockElement) return;
    events++;
    if (Math.abs(e.movementX) > limit() || Math.abs(e.movementY) > limit()) {
      console.log(`[diag] movement spike t=${now()} dx=${e.movementX} dy=${e.movementY} window=${innerWidth}x${innerHeight} dpr=${devicePixelRatio} events=${events}`);
    }
  }, { capture: true, passive: true });
  let last = performance.now();
  const frame = (t) => {
    if (t - last > 40) console.log(`[diag] long frame t=${now()} ${(t - last).toFixed(1)} ms`);
    last = t;
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) console.log(`[diag] long task t=${e.startTime.toFixed(1)} ${e.duration.toFixed(0)} ms`);
    }).observe({ type: 'longtask' });
  } catch { console.log('[diag] long tasks not reported by this browser'); }
  document.addEventListener('keydown', (e) => {
    if (e.repeat) return;
    if (e.code === 'F8') console.log(`[diag] mark forward t=${now()}`);
    else if (e.code === 'F9') console.log(`[diag] mark turn t=${now()}`);
  }, { capture: true, passive: true });
  document.addEventListener('pointerlockchange', () => console.log(`[diag] pointer lock ${document.pointerLockElement ? 'on' : 'off'} t=${now()}`));
  console.log(`[diag] on t=${now()} wall=${new Date().toISOString()} window=${innerWidth}x${innerHeight} dpr=${devicePixelRatio}`);
})();
