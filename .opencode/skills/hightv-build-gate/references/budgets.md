# Performance, visual, and data budgets

Measured on the worst-case device (the 2019 box). Every phase gate is a
number or a screenshot — "feels fine" is not a gate.

## Performance (on-device, instrumented)

| Metric | Budget | Method |
|---|---|---|
| Cold start | < 800 ms | `am start -W` TotalTime |
| Frame rate, sustained, any interaction | ≥ 50 fps; p95 < 20 ms, p99 < 33 ms | in-app frame instrumentation |
| Focus latency (keypress → visible change) | < 100 ms | in-app timestamp: key event → render |
| Query → results (search) | < 50 ms | in-app timer |
| Channel click → first video frame | < 2 s | in-app timer |
| RSS steady / idle at home | < 120 MB / < 80 MB | `dumpsys meminfo` |
| APK size | < 60 MB | build artifact |

## Visual (screenshot-audited every rung)

- Zero blank flashes — every transition covered by a state
- Zero perceptible jank during focus traversal (backed by the p95/p99 gate)
- Real type scale (display/title/body/caption; tabular numerals on numbers)
- Focus: glow + 1.06× + 150 ms easing (GL tiers) / glow + border (software)
- Every image: LQIP blur-up → skeleton → fallback gradient, never empty
- Screen-enter choreography per the motion spec
- Audit: `adb screencap` per screen, side-by-side vs design spec

## Data (every screen)

- No mocks in shipped rungs
- Disk cache + TTL: playlist 12 h · EPG 6 h · TMDB/Cinemeta 30 d ·
  weather 30 min · sports 60 s · podcasts 7 d
- Offline: last-good cache + banner; errors surface with retry, never silent
- All four states: loading / content / empty / error
