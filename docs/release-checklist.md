# Glass 0.1.52 release checklist

**Private test build.** Keep Now Playing quiet when there is no active media in a Discord call.

- [x] Reproduce the old fallback with synthetic voice state. The original routing returned a meter for an idle player in a call. Verify idle, paused, resumed and paused again, then leave voice. Exercise all four combinations of band analysis and player preference.
- [x] Check the route after processing a timer tick so the previous player cannot supply a stale meter reading on pause.
- [x] Formatting, strict Clippy, 893 standard tests, 54 additional app tests and eight offscreen compositor tests passed.
- [x] Verify the signed update (2,922,518 bytes), installer (3,127,576 bytes), portable archive (2,613,570 bytes) and simulated recovery.
- [ ] Verify the installed build during a live Discord call with the player idle, paused and then playing. The offline checks used synthetic inputs only.

## Previous release 0.1.51

**Private test build.** Separate the green Discord voice response from the existing media glow.

- [x] Check independent and simultaneous levels, missing targets, process inclusion and exclusion, unknown routes, self, mute, zero volume and deafen. Verify separate colours, shared intensity, reduced motion and Calm.
- [x] Formatting, strict Clippy, 892 standard tests, 54 additional app tests and eight Windows Composition tests passed. The offscreen visual used generated signals at 50%, 80% and 100% intensity. Checks covered interruptions, resize and recolouring.
- [x] Verify the signed update (2,924,568 bytes), portable archive (2,614,411 bytes), installer (3,129,624 bytes) and simulated recovery.
- [ ] Test a desktop call with concurrent music, interruption, separate headset, reconnect and different monitor placements. No live audio was sampled during this release.

## Previous release 0.1.50

**Private test build.** Fit the horizontal Discord pill to the wider of the two lines outside voice.

- [x] Reproduce the short name and Busy status case. Before the fix the text used 24.57 of 105 logical pixels. Verify both compact and regular layouts at three bar heights with a short, medium and long name, a missing status and an eight-person voice call.
- [x] Inspect Dark, Light and Metro offscreen profiles using the production width calculation. Verify equal configured insets, a bounded long title and preserved avatar stacks.
- [x] Formatting, strict Clippy, 889 standard tests, 54 additional app tests and six offscreen Windows Composition tests passed.
- [x] Verify the signed update (2,924,029 bytes), portable archive (2,612,771 bytes), installer (3,128,600 bytes) and simulated recovery.
- [ ] Verify status changes, transitions into and out of voice and title scrolling on a connected live account.

## Previous release 0.1.49

**Private test build.** Native notification bell, Discord profile outside calls, update notices and an uninstall entry under About.

- [x] Check the Explorer notification button and Discord account control with permission, read-only. Exercise unread parsing, ambiguous or missing controls and presence fallbacks.
- [x] Inspect offscreen notification, profile and update renders. Check update button placement on 12 themes across four edges, separate hit targets, stale consent, persistent mute, installed versus portable settings and removal review.
- [x] Formatting, strict Clippy, 888 standard tests, 54 additional app tests and six offscreen Windows Composition tests passed.
- [x] Verify the signed update (2,922,152 bytes), portable archive (2,611,573 bytes), installer (3,126,552 bytes), simulated recovery, tampered files and release metadata checks.
- [ ] On a managed installation, click the Windows bell on each display and verify that the dot follows notification changes. Switch Discord presence and enter and leave a call with a connected account.
- [ ] Test the next real update offer, mute across a restart, confirm the installer handoff and rehearse removal with maximised windows on multiple displays. Check work areas and taskbars after exit.

## Previous release 0.1.48

**Private test build.** Show each selected launcher immediately in Settings. Keep the last confirmed work area available for rollback while changing dock height.

- [x] Reproduce the missing Dark to Mac launcher before editing. Exercise 132 ordered theme pairs with Settings on either screen. Each test clicks through the transition, redraws after a timeout, switches back and forward without a timer, and checks auto-hide on exit. Verify the synthetic window list stays in place.
- [x] Exercise a secondary-only change through the accessible display editor. Verify the primary theme stays in place. Inspect the offscreen picker and bar renders.
- [x] Check fixed-edge reuse, changing dock heights, failed resize recovery, monitor geometry changes, one bounded retry, targeted notifications and rejection of broadcast recipients.
- [x] Formatting, strict Clippy, 878 standard tests, 50 additional application tests and six offscreen Windows Composition tests passed.
- [x] Verify the signed update (2,895,474 bytes), portable archive (2,587,461 bytes), installer (3,099,928 bytes) and simulated recovery.
- [ ] On a live desktop, rapidly alternate split and single bars on both screens. Check for missing frames, Explorer flashes and stale hit regions. Verify maximised app placement, normal restore bounds, focus, fullscreen media, sleep recovery and exit. The offline run made no desktop changes.

## Previous release 0.1.47

**Private test build.** Reconcile the launcher on the first frame of a theme switch. Signal layout changes directly and correct maximised windows left at the old work area.

- [x] Formatting, strict Clippy, 873 standard tests and 50 additional offline checks. Reproduce Linux to Dark with Settings open before the fix. Exercise all 132 ordered pairs of twelve themes with Settings on either monitor, using a synthetic running app. Check the first and following layouts.
- [x] Test a synchronous settings message against a message-only window on a different thread and check that repeated wake signals coalesce. Verify border preservation at different monitor origins, unchanged targets and exclusion of changed frames.
- [x] Inspect light and dark selector renders. Verify aligned targets across nine form widths and the four-display editor. Test Mac and Linux with all four launcher edges, both menu preferences, dock reveal, fixed reservations and per-monitor persistence.
- [x] Verify the signed update (2,896,242 bytes), portable archive (2,583,419 bytes), installer (3,100,440 bytes) and simulated recovery.
- [ ] Check the compositor and maximised apps on real monitors during repeated theme changes. Verify app-specific resizing, focus, normal restore bounds, full-screen exclusions, recovery and exit. Offline tests do not resize desktop apps or broadcast a settings change.

## Previous release 0.1.46

**Private test build.** Reveal side launchers on hover by default, keep Start search off the Frosted dock and check each session work area after requesting it.

- [x] Formatting, strict Clippy, 868 standard tests and 47 additional offline checks. Simulate a 48 px Explorer strip on 2560×1440 and 1920×1080 displays with different header heights. Cover a stable request, one retry, repeated rejection and a competing reservation.
- [x] Check Linux reveal and retraction with unchanged work area, fixed side overrides and the first app slot in both Frosted modes. Inspect offscreen renders with synthetic icons.
- [x] Verify the signed update (2,886,665 bytes), portable archive (2,571,378 bytes), installer (3,090,712 bytes) and simulated recovery.
- [ ] Check both real Windows work areas and visible maximised frames after a theme switch and Explorer refresh. Watch the second monitor for flashing and check recovery on exit. Offline checks cannot establish whether Explorer keeps the requested work area.

## Previous release 0.1.45

**Private test build.** Register fixed edges with Windows, stop repeated work-area writes and use separate pill popouts by default. Remove the doubled white edge on Metro and Frosted. Use a blue tile treatment on Metro.

- [x] Formatting, strict Clippy, 867 standard tests and 47 additional offline checks. Simulate both screen sizes, default and fixed docks, altered Windows work areas, negative origins and all twelve themes.
- [x] Inspect both modes of Metro and Frosted offscreen and check outer strokes and panel anchors. The catalogue uses synthetic icons.
- [x] Verify the signed update (2,883,975 bytes), portable archive (2,570,884 bytes), installer (3,088,152 bytes) and simulated recovery.
- [ ] Verify real Explorer registration and reflow, including maximised apps open before the theme changes. Watch monitor two with a stationary pointer, then test edge reveals, full-screen video, exit and recovery.

## Previous release 0.1.44

**Private test build.** Frosted and Metro support System, Light and Dark modes. Standard and large Start menus include cards, two columns and a solid footer. External launches share the taskbar bounce.

- [x] Formatting, strict Clippy, 865 standard tests and 46 additional offline tests passed. Setup, signing and preparation fixtures passed.
- [x] Inspect offscreen Start and dock layouts with synthetic apps. Cover click targets, negative monitor coordinates, reservation bounds, launch deduplication and reduced space.
- [x] Verify both optimized builds, the signed update (2,884,305 bytes), installer (3,086,104 bytes) and portable ZIP (2,568,155 bytes). Simulate update, tamper rejection and recovery offline.
- [ ] Verify real icons, backdrop, motion and edge activation on mixed-DPI displays. Check maximised and true full-screen windows separately.
- [ ] Verify session work areas after display sleep, exit and recovery. Check for changes made by other bars before restoring. Keep the previous build for rollback.

## Previous release 0.1.43

**Private test build.** DirectWrite centres the visible digits in notification badges. Ordinary text and badge position are unchanged.

- [x] Reproduce low digits with the previous renderer. Verify the rasterized bounds of 14 counts. Check the offscreen 4 at 100%, 125%, 150% and 200% scaling.
- [x] Pass formatting, strict Clippy, both optimized builds, 863 standard tests and 42 offscreen checks. Verify the signed update (2,854,295 bytes), installer (3,058,968 bytes), portable archive (2,542,282 bytes) and simulated update and recovery.
- [ ] Check count centring on the installed desktop during hover.

## Previous release 0.1.42

**Private test build.** White counts on red overlap the top-right of running app icons. Space for the indicator stays within each button as the count changes.

- [x] Reproduce the inset position on 0.1.41. Check upper-right overlap, colour independence, compact slot bounds and the existing pinned count lifecycle. Inspect the offscreen app icon at 16, 26 and 44 logical pixels with three sample counts.
- [x] Pass formatting, strict Clippy, both optimized builds, 863 standard tests and 41 offscreen checks. Validate the signed update (2,855,172 bytes), standalone installer (3,059,480 bytes), portable ZIP (2,542,071 bytes) and simulated recovery.
- [ ] Check the installed 0.1.42 badge while hovering and switching taskbar edges.

## Previous release 0.1.41

**Private test build.** Taskbar badges now read explicit notification counts from Explorer help text and match pinned app labels. The reader ignores ambiguous windows and conflicting counts. Apps must expose a supported numeric indicator to Windows.

- [x] Reproduce a missing badge with the previous reader. Confirm that the repaired reader returns one matching count across two hidden Explorer bars, including after app discovery.
- [x] Pass formatting, strict Clippy, both optimized builds, 862 standard tests and 41 offscreen checks. Verify badge updates and removal on a pinned launcher. Inspect numeric badges at three icon sizes.
- [x] Check the signed update (2,855,067 bytes), standalone installer (3,059,992 bytes) and portable ZIP (2,542,705 bytes). Verify setup, recovery and simulated updates, including rejection of modified packages.
- [ ] Verify badges on the installed 0.1.41 desktop as counts change. Test more app providers and Windows languages.

## Previous release 0.1.40

**Private test build.** The clock’s Home panel has a compact media player, a Focus switch, labelled Stash actions and a shorter calendar when there are no events. Windows work area handling is unchanged.

- [x] Pass formatting, strict Clippy, the frozen release builds, 859 standard checks, 39 offscreen app checks and one isolated Home render. Check Home control layout across ten themes.
- [x] Validate the signed update (2,853,652 bytes), standalone installer (3,058,456 bytes) and portable ZIP (2,542,745 bytes). Verify the two bundled public client registrations, simulated update and rollback paths, and rejection of altered packages.
- [ ] Check desktop blur, motion and live controls on both displays after installation. Repeat the open sign-in and recovery checks below.

## Previous release 0.1.39

**Private test build.** The installed and portable editions share the existing local signing identity. Use the installed edition to retain Spotify sign-in on this PC.

- [x] Run formatting, strict Clippy, frozen release builds, 857 default tests and 39 additional offscreen checks. Exercise the silent Discord retry policy, transient Spotify failures, and portable data placement.
- [x] Verify the signed update (2,850,173 bytes), standalone installer (3,053,848 bytes), and signed executable in the portable ZIP (2,536,766 bytes). Check preparation, signing, setup, staged reuse and tamper rejection offline.
- [ ] Rehearse a cold sign-in with Discord delayed, a temporarily offline network, and a real Spotify token refresh. Verify saved pins after sign-out.
- [ ] Exercise the portable desktop, exit and supervisor recovery separately from the installed app. Confirm Windows work areas and alignment on all supported edges with each theme.

## Previous release 0.1.38

**Private test build. Hold public distribution.** The Windows x64 update is 2,848,613 bytes. The standalone installer is 3,051,800 bytes. Both use the existing local test identity.

## Checks for 0.1.38

- [x] Verify the signed update and standalone installer, including both publisher registrations. Simulate upload, download, staged reuse, recovery and rejection of altered packages. Gmail still requires a separate Google registration.
- [x] Pass formatting, strict Clippy, frozen release build and 908 tests including the installed supervisor's simulated slow wake. Startup and portable recovery retain their original limits.
- [ ] Exercise monitor sleep and wake on both displays. Verify that Explorer remains available during recovery, the overlay reattaches, and Ctrl+Alt+Shift+R still exits safely. Check the installed upgrade and rollback separately.

- [x] Check pinned Start folders, individual launchers, file-hover routing, indicator parsing and expiry, colour conversion, forecasts, playback timeline and meter layouts. The combined offline selection passed 855 standard checks, 39 app trials, 13 platform checks and one isolated renderer test. Seventeen opt-in checks remain outside the selection.
- [ ] Verify real Explorer drag enter, dwell, preview selection, release inside the receiving app, cancellation and cross-display movement. Check native badges and progress when Explorer is hidden, unavailable, or mirrored. Measure indicator reader idle cost and confirm disabling it releases the worker. Verify the clipboard and forecast actions with permission.

- [x] Verify the local development executable contains the same public Spotify and Discord identifiers as the signed private package. Keep registration separate from consent.
- [x] Exercise the framework, per-display layouts, Start tools, calendars, feeds, dashboards and track changes offline. The integrated checks passed 823 standard tests, 40 additional controls and platform tests, and one isolated rendering test. The signed update fixture used the prior release.
- [x] Recheck after the clock, launcher, shortcuts, paper, portable layouts and timer changes. The latest selection passed 834 standard tests, 36 app tests, 13 platform checks and one isolated renderer trial. Two earlier glow checks missed a beat. After separating test capture from the compositor’s dispatcher, three successive release-mode interruption runs passed without changing thresholds.
- [ ] Check the real folder and layout pickers, new battery targets, focused Ctrl+W, paused and expired timers after restart, unobscured previews, account reconnects and uninterrupted track changes on the installed package. Review accessibility, high DPI, idle cost and visible frame delivery with permission.
- [ ] Repeat the live checks below with this exact package.

## Verified offline for 0.1.37

- [x] Run formatting, Clippy with warnings denied and the locked release build. Pass 782 default Rust tests and 31 additional tests selected for offline verification. Leave the other 21 opt-in tests for a separate run.
- [x] Exercise 10 themes across four edges at four display sizes, including portrait. Check the launcher, panel placement, glow response to synthetic audio interruptions and Windows Calculator icon decoding offscreen.
- [x] Check the Setup account handoff and illustrated guides with simulated controls. Verify the release executable contains the publisher's public Spotify and Discord IDs. Provider approval and live consent still need testing.
- [x] Verify signatures, all eight embedded setup files, and the upgrade path from 0.1.36 against the cached recovery kit. No installation or app restart.
- [x] Exercise simulated GitHub publication, staging, checksums, tampering, missing or malformed rollback information, helper conflicts, idle gating and controller handoff using the signed archive.

## Previous checks on 0.1.36

- [x] Format, lint with warnings denied, compile all test targets and build release binaries with the locked dependency graph. No new runtime dependencies.
- [x] Validate all eight embedded files in the [standalone installer](../packaging/README.md), both signed launchers, the signed package identity and matching account guide. Check the detected fresh install on the target machine without deployment.
- [x] Exercise offscreen Welcome, Preferences, Review, Accounts and Finish controls for manual installs and upgrades. Simulate all three provider routes, launch opt-out, failure and retry.
- [x] Simulate disabled protection, cancellation, rate limits, missing manual points, retry and opting out. Check that unrelated failures stop the install. Verify the desktop layout, compact scrolling, motion and button states offscreen.
- [x] Exercise removal review, cancellation, a changed installation and failure to exit with simulated processes and controls only.
- [x] Check the fresh-install checkbox, opt-out, update and removal plans with synthetic controls. Compile the activation adapter and Rust test targets without starting Glass, Setup or native tests.

## Earlier checks on 0.1.32

Repeat these checks before public distribution.

- [x] Exercise cancellation, retention of a verified setup copy, reopening Setup with a simulated launcher, and rejection of altered or extra files.
- [x] Test [private GitHub updates](updates.md) with simulated releases. Check digest, version, signature, previous kit, activity and administrator helper guards. Simulate apply and recovery handoff without replacing a package.
- [x] Check the public signing policy against test cases for trust and timestamp failures.
- [x] Check [publisher client IDs](provider-setup.md) with synthetic registrations, existing saved links and manual fallback. Check internal links in the illustrated guide.

## Required before public release

Keep the repository and release private until the owner has tested the complete installation process.

- [ ] Test the signed standalone installer live, including temporary file cleanup, restoring from a declined prompt, provider approval and refusal, checked launch, opt-out and relaunch.

- [ ] On a clean Windows account test fresh setup with **Start Glass when I sign in** checked and unchecked. Check the Windows startup state, next sign-in, first open, **Done**, and returning to **Settings → Accounts**. Confirm upgrades preserve startup on and off without reopening setup.
- [ ] On Start, search, Quick launch and the bar, check **Properties** and approve and cancel **Run as administrator** for a known test program. Verify Glass stays unelevated and the selected file matches the icon.
- [ ] Set a short date and seconds, then check midnight rollover. Move and resize freely and with **Snap to grid**. Check each corner control at both tilt extremes, at display edges and with reduced motion. Restart Glass and verify saved placement and formats.
- [ ] Verify that opening Setup and cancelling keeps Glass running. Test permission refusal, disconnect, exit and removal with and without the administrator close task. Confirm Explorer, startup and shortcuts return to the expected state and record all retained data.

- [ ] Obtain an issued signing identity, verify the timestamp and chain on a clean machine, and test migration from the test publisher separately. Never ask customers to trust a test certificate.
- [ ] Confirm provider approval for Spotify and Discord and obtain a Google Desktop registration for Gmail. Verify fresh setup without developer fields, cancelled consent, restart, expiry, revocation and unlink on a second account.
- [ ] Complete the remaining opt-in runtime tests in an authorised environment. Exercise Wi-Fi changes and Ethernet fallback on real hardware.
- [ ] Rehearse clean install, restore point failure, optional startup, exit, emergency recovery and repeated crashes. Verify the original taskbar and shortcuts return. Check elevated window closing both with and without the optional helper.
- [ ] Exercise an actual signed GitHub release on an isolated machine, including manual and idle restart, renewed activity, blocked helper, interrupted upgrade and rollback. Confirm the updater runs independently of the package being replaced.
- [ ] Rehearse removal from Settings and the original kit, including cancellation. Confirm startup and optional helper removal. Verify the documented retained recovery data, setup copies, optional Codex hooks and separately managed certificate.
- [ ] Compare all themes, plugins, taskbar, live previews and widgets on mixed-DPI displays. Check reconnection, hidden modules and fullscreen interruptions.
- [ ] Measure [whole-app performance](performance.md) at idle and under load, including every Glass process, GPU usage, displayed frame times and memory after repeated activity.

### Performance evidence so far

An isolated offscreen media pill test during development submitted 480 frames in four seconds at 125% scale. CPU time was 391 ms. Frame preparation took 0.493 ms at p95 and 0.699 ms at p99. The test process reached 18.4 MiB sampled private working set and 62.6 MiB peak total working set. The GPU counter was unavailable. This test predates the last Setup handoff change and cannot establish desktop memory, displayed frame rate or end-to-end latency.
