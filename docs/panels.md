# Home, media and system panels

For historical HTML comparisons use `panels.js`, `extras.js`, `dock.js`, `player.js`, `player.css`, `events.js`, `input.js` and `surfaces.css`. Use [Settings](settings.md) to exercise every combination of conditional controls. See [M07](../crates/ui/README.md) for timing. Leave a case open if the native source or control is unavailable.

## F08 · Home

- [ ] `PAN-001` Open Home from the clock, the player's Home shortcut, Home pill, guide or Timer shortcut. Repeat to dismiss. Header shows the full UK weekday, day and month plus the Home panel settings shortcut.
- [ ] `PAN-002` Independently enable media, timer, Stash, To-do, Notifications and calendar. Show only enabled tabs in that order for Stash, To-do and Notifications. Switch to the first eligible tab, remove the strip if none remain.
- [ ] `PAN-003` Use the saved focus duration as the initial number. Type 1–999 minutes, toggle Focus, start by Enter or Start and show the countdown in both places.
- [ ] `PAN-004` Round remaining seconds up against the deadline. Pause, resume and cancel without leaving stale pill text. Test rollover after suspension and one expiry alert.
- [ ] `PAN-005` Keep Focus distinct from timer running or paused, including the shortcut in Quick Settings. Verify the Focus, Timer and Paused pill states and pause or resume button.
- [ ] `PAN-006` Stash tab has Open stash, Saved here, Add a picture, Try screenshot and up to four rows with previews, labels and keep indicators.
- [ ] `PAN-007` To-do accepts trimmed nonempty tasks up to 180 characters via Enter or Add. Toggle completion, strikethrough and tick. Delete a single item, show the empty state and verify persistence.
- [ ] `PAN-008` Notifications shows an app icon, message and dismiss button per entry. Check newest first, dismiss individually and return to the caught-up state.
- [ ] `PAN-009` Calendar shows month and year, Today and previous or next month. Compare Monday and Sunday week starts, exact row count, adjacent dates, today, selected and busy indicators.
- [ ] `PAN-010` Select a date, show its events or the holiday or empty message. Use the date-specific input prompt. Add trimmed nonempty events up to 140 characters by Enter or Add and delete independently.
- [ ] `PAN-011` Reflect changes on the desktop calendar and preserve events across restarts. The desktop calendar can open Home on a chosen date. Check leap day, midnight and different time zones.

## F09 · Media pill and transport

- [ ] `PAN-012` Compare the compact player, simple media layout and personalised greeting. Greeting uses morning before noon, afternoon before 18:00 and evening thereafter.
- [ ] `PAN-013` Simple media shows artwork, title, artist and five equaliser bars. Check playing, paused and scrolling-title settings.
- [ ] `PAN-014` Spotify layout shows album art, a 15 px source badge, title, artist, previous, circular play or pause, next and speaker. Cover and text open the player and playlist picker without triggering transport.
- [ ] `PAN-015` Match 215 px minimum player width, 26 px transport buttons, title limits of 144 px and 94 px at 1100 px or narrower. Check overflow, ellipsis and marquee only for titles wider than their container.
- [ ] `PAN-016` Keep the artwork tint setting on the pill and Home player. The HTML palette represents sample artwork. Check missing art, source changes, fallback and full readability with zero backing.
- [ ] `PAN-017` Hover or focus speaker to show volume, click to pin or unpin, click elsewhere to unpin, Escape to close, and re-enter to show again. Prevent pill drag or accidental Home activation.
- [ ] `PAN-018` Position the 51 px flyout above or below according to the bar edge. Keep 7 px horizontal clearance. Preserve its own glass backing, 118 px vertical range, live percentage and mute action.
- [ ] `PAN-019` Player slider runs 0–100 in steps of 1, initially 76 in the demo. Wheel changes by 3. Keep both speaker glyphs in sync. Restore the saved pre-mute value or the preview fallback of 65.
- [ ] `PAN-020` The media pill wheel controls only player volume. Scrolling over clock and status changes master volume by 2 and shows a 1.5 s level meter. Reject unavailable player commands.
- [ ] `PAN-021` Home player repeats cover, metadata and transport. Show current and total time. Seek in one-second increments without overwriting the thumb during a drag. Advance after completion and wrap previous and next.
- [ ] `PAN-022` Keep the window preview and thumbnail transports synchronised. Verify repeated actions, track changes during input, no session, paused sessions and unsupported commands.
- [ ] `PAN-023` Choose a local audio file explicitly. Handle cancel, metadata arrival, playback refusal, seeking, completion, next track and cleanup. The preview multiplies player and master levels and uses a separate mute flag.
- [ ] `PAN-024` Compare Windows sessions for Spotify, Firefox video and live streams separately and together. Use only the reported source and commands. Disable volume if the audio session is ambiguous. No automatic tab inspection or Discord account access.

## F10 · Quick Settings

- [ ] `PAN-025` Open from the connectivity or volume group, Guide or Ctrl + period. Retain primary tile state, extra arrow actions, checkmarks and Back navigation.
- [ ] `PAN-026` Wi-Fi toggles independently and shows the chosen network or Off. The HTML choices are Home, Guest and Studio. Selecting a network re-enables Wi-Fi.
- [ ] `PAN-027` Bluetooth has On, Off and device labels with Headphones, Mouse and Keyboard example choices. Choosing a device re-enables it.
- [ ] `PAN-028` Sound shows current output and mute status. Sound detail switches between Speakers, Headphones and Display audio and includes Volume mixer.
- [ ] `PAN-029` Power mode has Best power efficiency, Balanced and Best performance. Distinguish this from the power action menu.
- [ ] `PAN-030` Brightness is 10–100, initially 84. Volume is 0–100, initially 48. Both step by 1. A zero range value mutes. Test both mute buttons and unmute.
- [ ] `PAN-031` Replace the shortcuts with the mixer. Use real levels and separate mute controls for eligible sessions on the default output. Compare 0–100 in steps of 1 with the HTML examples. Verify the same rows from both entry points.
- [ ] `PAN-032` Night light changes the demo wallpaper tint. Focus reflects the shared focus state. Pick colour updates the accent or opens Appearance when unsupported. Cancel leaves the previous colour.
- [ ] `PAN-033` Mixer takes the original Cast position and opens inside the panel. Airplane turns both radios off and the HTML preview turns both on when cleared. Treat real controls as separate capability checks requiring explicit user action.
- [ ] `PAN-034` The HTML simulated Snip and power actions. The installed desktop should open Snipping Tool, route Timer to Home and require confirmation for session actions. Cancel each power prompt. Verify all eight shortcut buttons return after closing the mixer.
- [ ] `PAN-035` In the background shows the ten demo entries from `backgroundApps` with name hints. Pin icons opens the list with selection checks. Adding a pin creates the tray group when needed.
- [ ] `PAN-036` Left or right click a tray item for its context menu. Verify independent pin and unpin, open and close. Keep third-party actions under their owners' control.
- [ ] `PAN-037` Footer opens Preview guide and Settings. No demonstration of devices, power states or tray entries counts as Windows integration.

## F11 · Stash and screenshot

- [ ] `PAN-038` Open Stash from the guide, Home, bar menu or Ctrl + Shift + Y. Focus Find, search case-insensitively, clear and switch between All, Text, Pictures, Files and Colours.
- [ ] `PAN-039` Match filtered row selection to the original item. Keep the first matching item selected after filtering. Test no matches, empty stash, repeated names and item removal.
- [ ] `PAN-040` Show thumbnails, colour swatches, file and text icons, labels and keep indicators. Show selected image or icon and content in the detail pane.
- [ ] `PAN-041` Save trimmed text via Enter or Save text. Limit to 500 characters, insert first, reset filter and query and select it.
- [ ] `PAN-042` Keep or unkeep, move kept items to the top without losing selection, remove individually and clear from Privacy. Never monitor the clipboard in the background.
- [ ] `PAN-043` Import PNG, JPEG or WebP explicitly. Cancel or reject invalid content safely. Show Annotate image only when suitable.
- [ ] `PAN-044` In the HTML reference only, simulate Snip using the reference wallpaper or selected picture, close the source panel, prepend the timestamped picture and reveal the captured thumbnail in the pill. In installed Glass, check that Snipping Tool can be dismissed without generating a picture and inspect clipboard history only on request.
- [ ] `PAN-045` Open annotation from the screenshot pill or an image. Scale pointer coordinates to the 1200 × 675 reference canvas, maintain capture during strokes and use a round 5 px tip.
- [ ] `PAN-046` Verify the four colours `#ff7259`, `#ffc348`, `#55dcab` and `#ffffff`. Clear drawing restores the original. Close discards changes. Save to stash creates a separate picture and replays the preview.
- [ ] `PAN-047` Apply a local wallpaper independently from picture import. Keep the session-only picker data out of persistent state. Missing images must leave a usable layout.

## F12 · Priority and feedback

- [ ] `PAN-048` Check competing states in priority order. Alert, screenshot, temporary volume, active or paused timer, player, simple media, then greeting. Test the next underlying state after each timeout.
- [ ] `PAN-049` A notification adds a history item, opens the bar and shows a bell, title and text. A newer alert resets its deadline. Clicking it opens Home at Notifications.
- [ ] `PAN-050` Verify the configured timeout, return to the underlying state and rescheduling of auto-hide. The HTML falls back to a banner under Do not disturb or when pill alerts are off. Track this explicitly.
- [ ] `PAN-051` A new screenshot clears the current toast. Its deadline adds 560 ms to the configured duration. Verify replacement by another capture, interrupted flight and navigation to edit.
- [ ] `PAN-052` Check timer expiry, preview notification, calculator answer, local import, clear-history and error banners. Replace an existing banner cleanly. Default lifetime is three seconds.
- [ ] `PAN-053` Confirm permitted notification access only after opt-in. Verify rejection, revocation, sensitive content and no event duplication. A local preview alert proves no external capability.
