# Glass 0.1.32 release checklist

**Private test build. Hold public distribution.** The Windows x64 setup archive is 2,476,379 bytes. The package uses a local test signature. No release has been published for this version.

## Verified offline

- [x] Format, lint with warnings denied, compile all test targets and build release binaries with the locked dependency graph. No new runtime dependencies.
- [x] Validate the eight files in the [setup kit](../packaging/README.md), the signed package identity and matching account guide. Preflight upgrades from 0.1.25 through 0.1.31.
- [x] Exercise cancellation, retention of a verified setup copy, reopening Setup with a simulated launcher, and rejection of altered or extra files.
- [x] Test [private GitHub updates](updates.md) with simulated releases. Check digest, version, signature, previous kit, activity and administrator helper guards. Simulate apply and recovery handoff without replacing a package.
- [x] Check the public signing policy against test cases for trust and timestamp failures.
- [x] Check [publisher client IDs](provider-setup.md) with synthetic registrations, existing saved links and manual fallback. Check internal links in the illustrated guide.

## Required before public release

- [ ] Obtain an issued signing identity, verify the timestamp and chain on a clean machine, and test migration from the test publisher separately. Never ask customers to trust a test certificate.
- [ ] Register and approve the shared Spotify, Discord and Gmail clients. Build with their public IDs. Verify fresh setup without developer fields, cancelled consent, restart, expiry, revocation and unlink on a second account.
- [ ] Complete the runtime suite in an authorised environment. Two Windows tests were blocked by local permissions on a temporary hard link and a test message queue. Recheck the complete final build.
- [ ] Rehearse clean install, restore point failure, optional startup, exit, emergency recovery and repeated crashes. Verify the original taskbar and shortcuts return. Check elevated window closing both with and without the optional helper.
- [ ] Exercise an actual signed GitHub release on an isolated machine, including manual and idle restart, renewed activity, blocked helper, interrupted upgrade and rollback. Confirm the updater runs independently of the package being replaced.
- [ ] Rehearse removal from Settings and the original kit, including cancellation. Confirm startup and optional helper removal. Verify the documented retained recovery data, setup copies, optional Codex hooks and separately managed certificate.
- [ ] Compare all themes, plugins, taskbar, live previews and widgets on mixed-DPI displays. Check reconnection, hidden modules and fullscreen interruptions.
- [ ] Measure [whole-app performance](performance.md) at idle and under load, including every Glass process, GPU usage, displayed frame times and memory after repeated activity.

### Performance evidence so far

An isolated offscreen media pill test during development submitted 480 frames in four seconds at 125% scale. CPU time was 391 ms. Frame preparation took 0.493 ms at p95 and 0.699 ms at p99. The test process reached 18.4 MiB sampled private working set and 62.6 MiB peak total working set. The GPU counter was unavailable. This test predates the last Setup handoff change and cannot establish desktop memory, displayed frame rate or end-to-end latency.
