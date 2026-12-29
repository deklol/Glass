# Approved additions to Glass

These cases record user decisions since the HTML preview. They take precedence over earlier examples for media pill clicks and wheel input, the Cast tile and fullscreen behaviour. Keep the original comparison IDs. Verify the inherited glass, focus, animations, interruption and reduced-motion settings on each new view. These checks remain open until backed by build-specific evidence.

## Quick Settings and volume

- [ ] `ADD-001` Click the speaker in the clock and status group. The fourth shortcut is Mixer. Its tile and the button beside the volume slider open the same view within Quick Settings.
- [ ] `ADD-002` Check the attached transition at either bar edge and in floating mode. Back and Escape return to the shortcuts. Close and outside press dismiss the panel.
- [ ] `ADD-003` Compare app names and levels with Windows on the default multimedia output. Exclude system sounds, expired sessions, shared ownership and inaccessible targets. Distinguish same-name sessions.
- [ ] `ADD-004` Drag one app slider between 0 and 100, release outside its original bounds, scroll over its rail, use arrow keys and toggle mute. Verify the actual result in Windows. Check that neither master nor other sessions change.
- [ ] `ADD-005` Change the separately labelled system level and mute. Verify the endpoint and ensure app percentages are preserved. Exercise missing audio, access denial and an empty app list.
- [ ] `ADD-006` Scroll a long list away from the rails and use Page Up and Page Down. Check clipping, tab order, external volume changes, rapid edits and app arrival or exit during a drag.
- [ ] `ADD-007` Change output device, restart an app, reuse a PID and close and reopen the mixer while an update is pending. Reject obsolete row IDs. Stop collecting mixer rows after closing.

## Spotify and playback

For the current setup route, follow the [Spotify guide](accounts.html#spotify). The optional [Discord voice integration](accounts.html#discord) has separate consent, access and unlink checks. Spotify approval never grants Discord access.

- [ ] `ADD-008` Open the player from the media pill or Settings → Home panel. Clock and the Home shortcut still open Home. Check artwork, metadata, timeline, seeking, transport availability and empty state.
- [ ] `ADD-009` Switch between Auto and Spotify with Firefox and Spotify running together. Auto follows Windows. Spotify accepts one recognised Spotify session only. Verify unavailable, ambiguous, paused and disappearing sources.
- [ ] `ADD-010` Exercise the player slider, vertical flyout, mute and wheel. Verify the selected app or local player changes. Reject ambiguous player audio and never route the operation to master.
- [ ] `ADD-011` Paste a Spotify playlist link or URI, name it and pin it. Verify validation, duplicate rejection, a 64-pin limit, filtering, removal and persistence of only names and IDs.
- [ ] `ADD-012` Open a playlist through the registered Spotify handler. Verify a missing handler is reported. Opening a playlist must leave playback initiation and source switching under user control.
- [ ] `ADD-013` With explicit authorisation, exercise Connect, consent, refresh, pinning from the account and disconnect. Reject invalid callbacks, expired sessions, denial, timeouts and late results. Check bounded pagination and disclosure of truncated lists.
- [ ] `ADD-014` Verify no network request for local controls or pasted pins. Check clipboard access only on deliberate paste. Inspect preferences and diagnostics for credentials. Ensure disconnect clears the local account list and preserves explicit pins.

## Hardware monitor

- [ ] `ADD-015` Open from General or Processor. Pin, unpin and reposition Hardware monitor. Check its independent and shared opacity, edge placement and hidden states. Keep the seven original groups by default.
- [ ] `ADD-016` Compare CPU utilisation, busiest GPU engine, dedicated VRAM usage and capacity with measurements for the selected physical adapter. Test multiple GPUs, adapter loss and counter resets.
- [ ] `ADD-017` Verify GPU and CPU temperatures against available sensors. With missing, ambiguous or stale readings, check that a dash replaces the value. No provider installation or elevation.
- [ ] `ADD-018` Click each graph to expand and collapse it. Check narrow windows and scrolling. Inspect timestamps, gaps after a pause, history up to two minutes and the 121-sample bound.
- [ ] `ADD-019` Close the unpinned monitor. Confirm hardware sampling stops, cached history clears and late readings from the previous session stay out after reopening.

## Gaming mode

- [ ] `ADD-020` In General, turn Gaming mode on and choose modules. Check All, None and individual pills and desktop widgets. The switch defaults to off. Only the switch and selected IDs persist.
- [ ] `ADD-021` Check borderless fullscreen, a fullscreen browser video, ordinary maximised windows, shell surfaces and protected processes. Compare exact client bounds on displays with differing scales.
- [ ] `ADD-022` Alt+Tab, minimise, resize or leave fullscreen. Keep selected items hidden until the detected process exits. Check simultaneous fullscreen applications and reused PIDs.
- [ ] `ADD-023` Disable the switch during a session. Restore the current layout without revealing manually hidden items. Check interrupted drags, open menus and restoring Glass from minimisation.
- [ ] `ADD-024` Try Fullscreen layout → Preview. Exit with a click or Escape without activating a control beneath the preview. Confirm the simulation never creates a process watch.
