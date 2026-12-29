# Glass 0.1.37 release checklist

**Private test build. Hold public distribution.** The Windows x64 update is 2,643,865 bytes. The standalone installer is 2,843,416 bytes. Both use the existing local test identity.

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
