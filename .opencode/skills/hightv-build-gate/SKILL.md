---
name: HighTV Build Gate
description: Run the full HighTV verification loop after any Rust-app change — cargo test, cargo-apk2 build, 16 KB alignment check, TV install, on-device gate, perf numbers. Use after every change set in rust-app.
---

## Workflow (run in order; stop and report on first failure)

1. `cargo test` in `rust/` and in `rust-app/` — all green, or stop.
2. Build the Android/Rust APK: `.\build-android.ps1` (auto-selects JDK 21 and
   NDK r30, builds arm64 release, checks alignment). `JAVA_HOME` must point to a
   real JDK with `bin\javac.exe`; otherwise cargo-apk2 picks Oracle's `javapath`
   shim and fails with `os error 3`.
3. Verify 16 KB alignment (bare `4`, not `-4`): `zipalign -c -P 16 4 <apk>`
   plus `llvm-readelf -Wl` LOAD `0x4000` and GNU_RELRO compliance on all `.so`
   files — must pass.
4. `adb connect 192.168.8.242:5555` → `adb install -r <apk>`
5. Cold start: `adb shell am start -W -n <pkg>/<activity>` — record TotalTime
   (budget < 800 ms on the 2019 box).
6. On-device gate: exercise the changed screens via `adb shell input keyevent`
   traversals; the in-app debug overlay (fps / frame p95 / RSS) must show
   p95 < 20 ms.
7. `adb exec-out screencap -p > "$env:TEMP\hightv-shots\<screen>.png"` for every
   changed screen (create the folder first; no `shots/` in the repo).
8. RSS: `adb shell dumpsys meminfo <pkg>` (budget < 120 MB steady).
9. Report pass/fail per step with the numbers. Never mark a phase done from
   a partial run. See `references/budgets.md` for the full budget table.
