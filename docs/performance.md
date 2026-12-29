# Performance verification

## Isolated renderer check

The ignored release test below times 480 synthetic media-pill draws at 125% scale after warm-up. It uses a compositor without a desktop target. Metrics cover only the test process. CPU time includes diagnostics and GPU driver work in that process. Frame-work timings exclude pacing waits and compositor presentation. Missing GPU counters stay null. Neither the working set nor the draw time predicts the complete shell’s RAM or displayed frame rate.

```powershell
cargo test -p glass-platform --release --frozen --lib -- composition::frame::tests::trial_media_pill_render_cost --ignored --exact --nocapture --test-threads=1
```

**Status** — Two windowed trials recorded measurements on the same Windows 11 machine. Neither used the desktop overlay or replaced the Windows taskbar. Numerical thresholds below are initial review rules. Set release limits from repeated baselines and visual checks.

## Portable observations

Both runs used hardware rendering and the normal Windows shortcuts. Windows reported a 4.17 ms refresh interval. The first session changed window size and included interaction, so the idle comparison was inconclusive. The second remained at 1280 × 800 and recorded a desktop sample. Different builds and workloads prevent a before/after speed claim.

| Measurement | First trial | Revised launcher trial |
| --- | ---: | ---: |
| Mean total working set | 97.94 MiB | 93.74 MiB |
| Mean private working set | 34.03 MiB | 31.43 MiB |
| Mean CPU as percentage of one logical processor | 10.27% | 3.44% |
| Mean GPU busy counter | 0.30% | 0.12% |
| Mean dedicated GPU memory | 48.79 MiB | 31.81 MiB |
| Measured application frame updates | 3,913 | 248 |
| Updates over the refresh interval | 63 | 5 |
| p95 update work | 1.157 ms | 1.529 ms |
| Longest single update | 111.456 ms | 197.066 ms |

All five slow updates in the second trial occurred in the first three seconds. Startup still needs investigation. The report counts application work and omits compositor-only animation frames. These counts cannot measure displayed FPS. Builds were also running during these sessions. Repeat with a quiet machine. Screen presentation, switching latency, both-monitor overhead and recovery from actual failure remain open.

## Opt-in trials

Normal startup leaves the sampler off. For an authorised run, use `tools/Test-Glass.ps1 -Scenario desktop` or `tools/Test-Glass.ps1 -Scenario switcher -AltTab`. Add `-Baseline <file>` to compare against a previous local `performance.json`. The native entry point is

```text
glass.exe --trial <new-absolute-run-directory> [--scenario idle|desktop|switcher|mixed] [--baseline <absolute-performance.json>] [--pins <absolute-layout.json>] [--alt-tab]
```

Each trial needs its own directory. The default scenario is `desktop`. In a trial, Alt+Tab stays with Windows unless `-AltTab` or the native `--alt-tab` flag is explicitly supplied. Both `switcher` and `mixed` require this flag. Repeat the same actions manually. A scenario names the expected workload and determines which evidence is required. It does not generate input.

| Scenario | Minimum evidence |
| --- | --- |
| `idle` | Let Glass draw its initial frame. Leave it still, with zero switch requests. Compare resources only. |
| `desktop` | At least 120 measured frames. Switch latency also enters the comparison if there are 30 or more requests. |
| `switcher`, `mixed` | At least 120 measured frames and 30 successful Alt-release activation requests. Include desktop interactions for `mixed`. |

All scenarios need at least 60 seconds **and** 60 polls. Allow extra time for startup. The sampler requests one poll per second. Both sampling coverage and valid observations for each required resource must reach 90%. The report covers the instrumented session, including startup. Use separate runs for repeatable workloads. Use the trace procedure below to isolate warm-up, steady state and settling.

### Reading performance.json

The report uses schema 1. Each available metric has a sample count, first and last observations, minimum, mean, nearest-rank p50, p95 and p99, and maximum. An unavailable series is null. `issues` identifies missing or invalid evidence. A missing GPU measurement is never treated as zero.

| Metric | Interpretation | Statistic and minimum allowance |
| --- | --- | --- |
| `cpu_core_pct` | Process kernel and user CPU time. One busy core is 100%. | Mean, 0.5 percentage points |
| `private_mib`, `working_mib`, `private_working_mib` | Private commit, total resident memory and private resident memory. The last requires Windows support. | Sampled peak, 4 MiB each |
| `handles` | Process handle count | Sampled peak, 8 handles |
| `gpu_busy_pct` | Busiest GPU engine attributed to Glass, across adapters | p95, 2 percentage points |
| `dedicated_mib`, `shared_mib` | Process GPU memory summed across adapters, reported separately | Sampled peak, 8 MiB each |
| `frame_work_us` | Elapsed time on the UI thread for frame preparation and submission, including waits inside those calls | p95, 150 µs and p99, 300 µs |
| `over_budget_pct` | `100 × over_budget / frames` using the requested scheduling period | Rate, 1 percentage point |
| `switch_request_us` | Listener Alt release to return from a successful activation request | p95, 1,000 µs |

Frame timing cannot demonstrate screen presentation, GPU completion or a missed refresh. Switch timing excludes the time the user holds Alt and cannot establish visible focus or input-to-photon delay. Inspect failures and cancellations separately in the trial journal. Memory peaks are sampled, so short spikes may be missed. The process totals include the cost of diagnostics.

### Regression decisions

Use the absolute path to an earlier `performance.json`. Keep its sibling `finish.json` with it. Both must be regular local files up to 64 KiB each. Glass checks the recorded status, exit code and duration and rejects a missing finish record, host failure, panic, incomplete journal or inconclusive run. Unsupported paths and malformed JSON fail at startup.

Compare runs only with matching scenario, trial shortcut setting, renderer, measurement build mode, debug setting, processor count, pixel dimensions, DPI and scheduling period. A size, DPI, renderer or period change within a run invalidates automated comparison. Duration, polls, frame count and switch count must each be within 10% of the baseline. Both runs must be on the same side of the 30-request threshold. Record and check the remaining environment and visual settings manually.

For each eligible statistic, flag regression when the increase exceeds **both** 10% of its baseline and the table's minimum allowance. `comparisons` contains the two values, limit and decision. `regressions` lists flagged statistics.

| Status | Meaning |
| --- | --- |
| `recorded` | Sufficient observations without a baseline |
| `ok` | Comparable observations with no threshold exceeded |
| `regression` | At least one statistic exceeded its threshold |
| `inconclusive` | Insufficient or incompatible evidence. Inspect any individual regression flags that could still be computed. |

Glass collects process timings and resource counters only for this report. The worker filters Windows GPU counter rows by the exact current process ID. It keeps numeric totals and discards instance labels. The report omits paths, titles, keys and identifiers. The timing buffers hold up to 131,072 frames and 4,096 requests. The resource worker stops at 3,600 polls and bounds its reusable GPU counter buffer at 4 MiB. Lost timings, reaching the poll cap or a sampler that cannot return within two seconds at exit make the result inconclusive. Use a fresh trial to collect more evidence.

## Controlled comparison

Use the local design specification for visual checks. Never run a third-party reference executable. Keep Windows composition enabled. The normal build tries hardware, then WARP if device creation fails. Use these separate release builds for comparisons. They require extra space for two build directories.

```powershell
cargo build --frozen --release -p glass --features glass-platform/measure-hardware --target-dir target/measure-hardware
cargo build --frozen --release -p glass --features glass-platform/measure-warp --target-dir target/measure-warp
```

Each measurement build requests just one D3D11 driver type, including during device recovery. Hardware mode rejects a DXGI adapter marked as software. If both features are enabled, WARP wins. Exclude combined builds from paired results. Keep both features off for distribution.

During an authorised trial, capture GPU activity with Windows Performance Recorder. In Windows Performance Analyzer, filter GPU activity by the Glass process ID, correlate adapter and engine with the installed GPU and record the trace, adapter identifier, driver, feature and executable hash. Separate Desktop Window Manager activity. WARP selects software rasterisation for Glass only. If the trace cannot establish the adapter, record it as unverified.

Use the same release profile, scene, assets, input sequence, window size, DPI, glass settings and animation curves. Record build identity, Windows version, GPU driver, power mode, refresh settings and background load. Compare blur on against blur on. Run a separate paired comparison with blur off. Reject improvements that reduce sharpness, effect quality, animation duration or coverage.

Capture a desktop baseline with Glass closed. Measure first launch separately from warm launches. For each configuration, warm up for 30 seconds, measure 60 seconds at rest, repeat the interaction sequence 30 times, then measure 60 seconds after settling. Repeat three times, alternating comparison order. These intervals define the test procedure.

## Workloads

| Stage | Exercise |
| --- | --- |
| R01 | Open one ordinary window with one pill. Hover, press, expand, reverse during expansion, close and reopen. Repeat with reduced motion. Inspect text edges, icon scale, blur, clipping and continuity at reversal. Minimise, restore and exit. |
| Full desktop | Show seven groups and four widgets. Sweep the launcher, open Start and Home, switch windows, preview thumbnails, resize widgets, change opacity, change media and refresh a fixed local news fixture. Repeat after moving between displays and returning from fullscreen. |
| Live switcher | Use a moving, non-protected video in a visible browser. Compare cold and warm open, cycling, partial tiles, scroll and cancellation with 1, 6 and 30 windows. Record first visible tile time, video freshness, focus delay, active DWM registrations and resource counts after dismissal. Run on single and mixed refresh displays. |
| Graphics allocation | Compare opened and closed switcher at the same DPI and pixel dimensions. At 3840 × 2160 a single 4-byte-per-pixel surface spans 33,177,600 bytes before alignment. The solid dimmer uses a colour brush. Measure the actual change in app and compositor memory separately. |

Run on each physical display, then both together. At 2560 × 1440 and 240 Hz the nominal interval is 4.17 ms. At 1920 × 1080 and 144 Hz it is 6.94 ms. Verify the active mode. A virtual machine can exercise functionality and recovery. Its virtual display, scheduler and GPU cannot establish physical frame delivery or input latency.

## Evidence and decisions

- **Frame pacing.** Correlate application updates with Windows compositor presentation traces per display. During continuous motion report displayed frame intervals in milliseconds, median, p95, p99, maximum and missed refresh opportunities. Separate intentional holds and idle frames. A submitted frame alone cannot prove a visible change.
- **Latency.** Timestamp input receipt, state change and first displayed response on a common clock. For switching, also measure time to the requested foreground window. Record failures separately. Reserve physical input-to-photon claims for synchronised external measurements.
- **Memory.** Record private committed bytes, private working set and dedicated and shared GPU memory separately in MiB at idle, peak and after settling. Track handles, live surfaces and cache sizes. Investigate repeated growth. Reuse stable surfaces and release obsolete thumbnails, oversized buffers and idle resources.
- **Idle and power.** Compare CPU time per second, wakeups, GPU activity and available energy counters against the closed baseline. Attribute compositor cost separately. Sample requested meters every two seconds on the bar or every second in the open detail panel. Share samples and stop when hidden. Use timers for data deadlines. Drive active animation from composition timing and stop when settled.

Retain trace references, sample counts, visual checks and per-run results. Report missing instrumentation as unverified. Resolve regressions before selecting a backend or declaring a stage complete.
