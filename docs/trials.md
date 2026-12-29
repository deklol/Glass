# Development trials

These instructions cover development builds. For a signed installation, sign-in, emergency recovery and removal, use [release and recovery](../packaging/README.md). The packaged supervisor and trial helper have different responsibilities.

## Desktop trial and recovery

The [historical corrections](coverage.md#desktop-trial-corrections) record issues found during DEV96 and DEV97. Check those behaviours again for each build. Use the helper and application from the same build. The archived HTML provides visual reference material where available. These trials do not require starting Smooth.

The primary widget window stays separate from the taskbar windows. **Keep space for the bar** uses the Windows strip when present. Disable it to set the inset manually. Oversized bars can extend over maximised windows. The taskbar context menu offers **Exit Glass and restore Windows**. The helper now requests restoration as soon as coverage is lost, before allowing time for a normal exit. Loss of the helper itself remains a separate failure case.

The separately authorised desktop test starts through the dedicated recovery launcher. Build it alongside the trial executable using `cargo build --profile trial --frozen -p glass-platform --example glass-desktop`. The windowed test script does not launch this mode.

The desktop launcher accepts a fresh absolute run directory and a local pin layout as its two arguments. It enables Glass Alt+Tab and the two-monitor overlay. It checks for responsive Glass windows on the monitors with Explorer taskbars before requesting a temporary hide. It leaves Explorer and the Windows work area settings intact. No startup entry is created.

**Ctrl+Alt+Shift+G** exits this trial. If Glass freezes, end only **glass.exe** in Task Manager. Leave **glass-desktop.exe** running to restore the Windows bars. Check with `target\trial\examples\glass-desktop.exe --status`. If both trial processes have stopped and Explorer's bars remain hidden, `target\trial\examples\glass-desktop.exe --restore` explicitly shows Explorer's taskbars. It does not restart Explorer. A simultaneous loss of both processes can require this manual recovery.

## Offscreen memory comparison

Build a separate measurement binary with `cargo build --frozen --profile trial -p glass --features glass-platform/measure-offscreen --target-dir target/measurement`. Keep the normal desktop helper and ordinary builds separate. Use only that measurement build with `--trial <fresh-absolute-local-directory> --desktop`. Omit `--alt-tab`. An ordinary build or an Alt+Tab trial can show real windows.

Check for `offscreen.displays`, the expected widget count, matching catalogue and photo counts and `context.offscreen = true`. The renderer draws the actual monitor layouts to hidden targets. It skips shortcut registration and visible desktop handoff. Use isolated copies of any previous settings and photos because the trial handoff can move a photo cache. Never use a live trial as the seed.

The short run draws 200 frames with a 40 ms pause between draws. Its status is normally inconclusive. Set `GLASS_LONG_SAMPLE=1` in the measurement process for 1,550 draws and check the report for sufficient samples. Compare private working set, commit, handles and frame work with matching builds, settings and monitor layouts. Forced redraw timing does not establish interactive frame rates or real idle CPU use.

The counter `offscreen.widgets_reused` counts completed layouts that reused the existing widget visuals. Time, photos, motion preferences, geometry and dock pointer changes must still reach the renderer. Count the widget plane separately from bar updates.

To isolate Windows GPU counter overhead, run an additional offscreen measurement with `GLASS_PROFILE_NO_GPU_COUNTERS=1` set only in that child process. Check for `offscreen.no_gpu_counters`, hardware rendering and absent GPU metrics. The normal measurement includes GPU counters. This diagnostic control is inconclusive by design and cannot serve as a performance baseline. Neither the desktop features nor the rendering device are switched off. The option is compiled out of ordinary builds.

For a cold start, compare the first draw, the draw that follows `catalog.loaded` and the subsequent monitor reflow separately. The first frame can be much more expensive than the 99th percentile. Compare the final primary layout and motion flag in `layout.json`. A matching layout still needs live image and timing checks.

With a saved newspaper, `news.photos.restored` counts pictures loaded into the edition. The first read records validated secondary pictures separately as `news.photos.deferred`. They remain in the existing cache. Entering the newspaper or navigating to an article starts a local background read. Test a section change, the reader, a save and a restart before comparing memory after browsing. Check the initial counts before adding later events so that the same pictures are not counted twice.

Return to the front page and leave the pointer outside the newspaper for at least 30 seconds. With no pending save, the worker verifies each secondary picture against its saved bytes before release. `news.photos.released_bytes` is compressed data released by the edition. The process working set can change by a different amount. Check offline reopening and make sure front-page pictures persist.

Run `cargo test --frozen -p glass-platform --lib catalogue_memory -- --ignored --nocapture` in its own process to measure retained memory after loading local icons. Run `compare_art` separately with the same arguments to check source dimensions, transparency masks and colour differences against the system image list. Loading the reference list itself changes process memory.

## Standard windowed runner

Build the optimised executable and matching source-line symbols with `cargo build --workspace --profile trial --frozen`. Keep the matching PDB and executable together with their recorded hashes. Do not distribute private debug symbols. Use a non-elevated Windows session. Confirm the required recovery point before opening Glass. Approving a diagnostic window does not authorise installing a package, changing startup, replacing Explorer or running deployment scripts.

## First launch

Use [Test-Glass.ps1](../tools/Test-Glass.ps1) from the workspace root with a hash verified independently from the build. Use `-WhatIf` for preflight. Without that flag the runner opens a visible, interactive app.

```powershell
.\tools\Test-Glass.ps1 -Scenario desktop -ExpectedHash $verifiedHash -CloseAfterSeconds 75
```

- The trial creates `target\trials\<id>` with a fresh settings folder. It will not reuse a previous trial. Its companion observer writes `<id>.observer.json` alongside the folder. Normal unpackaged Glass has a different settings store.
- New trials open maximised within the work area to show the full-width bar. The Windows taskbar stays visible. The desktop overlay is optional and remains alongside Explorer. In desktop mode the default **On every screen** draws a bar per monitor with the widgets on the primary screen in normal use. Use **Ctrl+Alt+Shift+G** to leave a responsive overlay. Use the window close button or **Alt+F4** with Glass focused to exit. The optional timer requests a normal close for that child only and waits if it hangs.
- For a hung trial use **Ctrl+Shift+Esc** or **Ctrl+Alt+Delete → Task Manager**. Confirm the Glass PID in the runner and end only that task. Forced termination can lose unsaved preferences or the last report. Check Explorer and Windows shortcuts before starting another trial.
- Keep the default shortcut setting for an isolated trial. Only the explicit `-AltTab` trial flag makes the Glass shortcut available. Normal launches use the saved setting, default on. Desktop mode, switching and tests that deliberately interrupt Glass need their own verification. Never terminate Explorer as a recovery step.
- The window is interactive. Launch, close, audio and media controls may act on real applications. Local wallpaper, catalogue, media and running-window data can be visible. Avoid live services and focus-sensitive tasks in the first run.
- Optional `-Pins` accepts an absolute local JSON path with `bar` and/or `start` arrays of unique catalogue labels. Each list has a 64-label limit. Only existing targets can appear. No file is executed from the layout. Keep personalised pins out of the source archive.
- Live preview rotation is opt-in. The ordinary switcher uses DWM. While a user drags a real thumbnail, Windows Graphics Capture can supply that single window on a compatible hardware renderer. Windows may show its recording indicator. The app does not store video or screenshots. Check denial, protected content and device loss separately.

## Reading evidence

`start.json` describes the trial. `events.jsonl` contains elapsed microseconds, fixed event names and numeric values. The writer queue is bounded to 256 records with a 32,768 event file limit. Lost records count against the result. `layout.json` contains recent anonymous group and icon rectangles in DIPs in x, y, width, height order, sampled at most once per second from layout. These prove neither final pixel placement nor animation delivery. `performance.json` contains the [resource measurements and comparison](performance.md).

`panic.log` starts empty. The first Rust panic attempts to write a source basename, line and code offsets inside Glass. Use the exact build and symbols for analysis. It cannot cover every native failure, forced exit, abort or power loss. A missing `finish.json` is incomplete evidence. On abnormal exit the independent runner tries to correlate a Windows Application Error with this executable, PID and run interval. It keeps only permitted fault fields. Never distribute the preferences folder as a diagnostic log.

| Exit | Meaning |
| --- | --- |
| 0 | Measurements recorded, or a valid comparison with no reported regression |
| 1 | Host failure, detected panic or observed abnormal termination |
| 2 | Invalid arguments or incomplete trial evidence |
| 3 | A comparable metric regressed |
| 4 | Inconclusive measurement or comparison |

Check the observer too. It checks the Explorer identity, process result, lifecycle records and balanced shortcut registration. A successful unhook is only one observation. Manually verify focus and the Windows switcher after disabling Glass, normal exit, closing mid-gesture, and an approved forced-exit rehearsal. A failed or incomplete scenario must not be used to establish a performance baseline.

## Comparing appearance and behaviour

Build `cargo build --frozen --release -p glass-platform --example compare`. Give `target\release\examples\compare.exe` two absolute local directories of corresponding PNGs. Use identical viewports, DPI, content, themes and animation times. Filenames must match exactly. Use zero-padded frame numbers. The utility compares decoded RGBA8 pixels with no rescaling. Output includes the number of changed pixels, mean channel error and an exclusive right and bottom bound. The exit codes are 0 for identical frames, 1 for a difference and 2 for invalid evidence. Supply already-approved frames only. This tool never takes screenshots.

[Compare-GlassCases.ps1](../tools/Compare-GlassCases.ps1) reads the 536 checklist IDs. With `-Csv` supply a UTF-8 file headed `ID,Status,Evidence`. Use `pass`, `fail` or `blocked` once per observed ID. Provide a nonempty evidence file next to the CSV for each pass or fail. The tool summarises human observations, rejects duplicates and leaves all unreported, failed or blocked IDs open. It never changes the checklist. An image match alone cannot verify interaction, keyboard navigation or recovery.
