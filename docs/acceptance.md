# Native feature acceptance

## Using the checklist today

The original HTML and DEV95 reports are historical references. For the current desktop controls see the [application guide](../crates/app/README.md). For installation evidence and pending rehearsals see [release and recovery](../packaging/README.md). The [illustrated account guide](accounts.html) explains optional Spotify and Discord access. Later desktop requirements take precedence over simulated states.

## Historical source status at DEV95

Both portable windowed trials closed cleanly with Explorer still running. The first review identified differences in magnification, icon clarity, pill sizes, spacing and alignment. The second identified blurry text and fast title scrolling. The revised text drawing, maximised trial and speed preference still need a live comparison. **All 536 comparisons were open at this checkpoint.** The [historical coverage report](coverage.md) mapped 351 IDs to source, 161 to Windows, data or consent dependencies and 24 to examples. Neither trial registered global shortcuts.

| Area | In the source | Still open |
| --- | --- | --- |
| Bar and windows | Saved app identity, launcher, Start, menus, live DWM switcher, placement, per-display bars, optional shortcuts and temporary examples | Try changed files, lost displays, live focus, shortcut conflicts and mixed DPI. Verify Alt+Tab routing and return to Windows when Glass closes. |
| Appearance and motion | Shared controls, text selection, on-demand UI Automation, separate glass and content motion, gallery, hover, ripple, zoom, sample window entry, exit and reversal | Compare frame sequences and appearance at matching scale. Check keyboard access, screen readers, interruption, reduced motion, resource use and device recovery. |
| Home and sound | Timer, tasks, calendar, Stash, annotations, session audio, mixer, optional Spotify library, example devices and opt-in alerts | Test live session identity, devices, account consent and failures. The preview’s Snip used the preview picture. Windows alert access requires a capable package. |
| Widgets and data | Editing, calendar, dock, local editions, opt-in public feeds, metadata, images, prices, fixtures, holidays, drive readings, hardware plots and Gaming mode | Check live publishers, artwork, cancellation, persistence, sensor availability and process exit. Weather, contributions and plan usage used offline examples in that build. |
| Deployment | Windowed default, optional desktop overlay and MSIX build, signing, backup, restore, rollback and removal source | Check publisher trust, signed identity, system protection, cancellation, retained data and recovery on a disposable VM after approval. That checkpoint predated package signing and installation. |

## Checklist index

| Checklist | Stable IDs | Scope |
| --- | --- | --- |
| [Bar, menus and windows](desktop.md) | BAR-001 to BAR-064 | Shared input, layout, Start, status, task switching and games |
| [Settings](settings.md) | SET-001 to SET-152 | All 12 pages, values, limits, conditional controls and resets |
| [Panels](panels.md) | PAN-001 to PAN-053 | Home, media, Quick Settings, Stash and feedback |
| [Desktop widgets](widgets.md) | WID-001 to WID-147 | Editor, clock, calendar, dock, newspaper, feeds and images |
| [Appearance and motion](../crates/ui/README.md) | UI-001 to UI-089 | Visual tokens and M01–M08 |
| [Source register](reference.md) | REF-001 to REF-007 | Source identities, actions, icons and state inventory |
| [Approved additions](additions.md) | ADD-001 to ADD-024 | Mixer, Spotify playlists, hardware monitor and Gaming mode |

The original inventory records **536 open checks** across the original 512 IDs and 24 additions. These overlap where a control needs separate visual, input and persistence checks. Preserve the IDs when updating a row. Add new IDs for newly discovered gaps. Keep changed requirements traceable to a user decision.

For each work unit, list the applicable IDs in the test record. Compare the relevant code paths with the reference before implementing. Record a build identifier, environment, observed behaviour and evidence for each verified ID. A checked box requires that evidence. Source coverage and a successful compilation do not establish native parity.

The HTML comparison files live in a separate archive. If they are available, use them for visual and interaction checks. Otherwise record the comparison as pending. Compare at the same scale, theme, layout and content. Preserve the control order, icons, typography, spacing, focus and transitions. Keep personal assets and data outside this repository.

These are acceptance cases. None is marked passed here. Record the build, Windows and display configuration, steps, observed result, evidence and any difference alongside each tested ID. Check pointer and keyboard access, interrupted actions and reduced motion. Reopen saved settings after a restart. A simulation, unavailable capability or fallback leaves the corresponding native case open for review.

## Shared controls and persistence

Pair these cases with [M01, M02, M03, M04 and M05](../crates/ui/README.md). Compare `page.html`, `glass.css`, `surfaces.css`, `settings.js`, `base.js`, `events.js` and `motion.js`.

### F01 · Settings and navigation

Open Settings from the bar and from a panel. Move through the reference sidebar, change interface scale from 75% to 130% and return to the original panel. Check focus, scrolling, labels, keyboard selection and Escape. Try floating panels and panels expanding from a pill. An unavailable shortcut must leave a clickable route. Keep the preview guide and its F1 recovery distinct from native shortcuts.

### F02 · Appearance and transparency

Switch Dark, Light and System themes. Test Live, Wallpaper and Solid, custom accent, blur, tint, shadows, wallpaper selection, motion speed, Springy, Calm and animations off. Change individual pill and widget opacity. Enable **Use one opacity for all**, try 0%, then 100%, restart and disable it. Recover each individual value, including the clock’s Text only preference.

At zero, remove the surface, rim, filter and shadow. Preserve content, news contrast and readable flyouts. Reset one pill to theme opacity, one widget to default opacity and one widget shadow to global strength. Other values must stay unchanged.

### F03 · Saved state and recovery

Reorder groups and pins. Change widget geometry, visibility, shortcuts, feed choices and colours. Add a task and calendar event. Restart and compare. Clear recent apps separately. **Reset layout** preserves pins and notes. Exercise invalid settings and an interrupted save. Recover usable defaults without overwriting recoverable user data. Keep temporary clips, imported preview media and window identities out of preferences.

## Bar and windows

Pair with [M06](../crates/ui/README.md). Compare `dock.js`, `windows.js`, `panels.js` and `input.js`.

### F04 · Bar and launcher

Start with Memory, CPU, Disks, Network, launcher, media and clock in order. Check 44 px equal heights, 8 px gaps, 26 px icons, 42 px slots and Windows Start. **Original** restores 40 px groups, a 46 px media pill and four dots. Adjust height, width, padding, spacing, radius, edge distance, meter width and magnification. Drag Start to move the launcher, then reorder a pin. Check running and active indicators, hide, restore, icon change, minimise and optional middle-click close. A missing target must never launch a different app.

### F05 · Start and search

Open Start by click or Ctrl + /. Check pinned apps, up to four recent entries, All apps and the profile, Explorer, Settings and power footer. Search apps, settings and permitted pictures. Try arithmetic, division by zero, a timer and no matches. Use arrows and Enter. Start pins and bar pins must remain independent. The HTML uses a saved app list and example power actions. On the desktop check the nickname, Windows name and missing-name fallback. Inspect power confirmations and cancel each one. Reserve real session changes for a separately authorised test environment.

### F06 · Window switcher and previews

Hover a running app for its thumbnail. Activate, close or drag the preview. In both windowed and desktop mode, hold Alt and tap Tab. Reverse with Shift, use arrows, release Alt to activate or Escape to cancel. Check fast taps, holding Tab for repeats, repeat gestures, minimized Glass and focus denial. Open Switch windows manually for filtering, Backspace, numbers, Enter, Delete and Escape. Close a target mid-selection and verify release never activates the replacement. Test unavailable thumbnails and real and example windows separately.

Open over playing browser video and compare motion during idle, cycling, resizing, dragging and clipping the first and last visible rows. Check first frame and immediate dismissal. Compare minimised, protected, paused and suspended windows separately. Check registration cleanup on dismissal. Put a window on another virtual desktop and verify Glass never selects it or changes desktops. Repeat after moving the selected target away. Confirm Escape restores focus only to an eligible prior window while Glass has focus.

Repeat with Rotate live window previews on and off. Check the Windows capture indicator, tilt, reduced motion, pointer release, owner change, source loss, resize, device reset and resource release. Confirm normal switching never starts a capture session.

With permission, check the native Windows switcher before launch and after disabling the preference, pausing, closing, quitting mid-gesture and forced termination in a VM. Check persistence and legacy migration. Verify Ctrl+Alt+Tab, Ctrl+Space, AltGr, Alt+F4 and ordinary typing remain available. Exercise unavailable hooks, delayed queues, competing utilities, elevated windows, a blocked UI, a modal file dialog, annotation, game suppression and recovery. No runtime result is implied by the source checks.

### F07 · Counters, games and displays

Inspect memory totals, CPU history, disk free and used space, and separate network rates against live measurements. Reject stale readings after disconnect. The HTML replays 30 samples and uses a disk snapshot. Toggle optional pills for wallpaper, screen time, weather, GitHub and AI limits. Screen time measures the preview session. The HTML used example forecasts, contributions and limits. For current builds, verify user-requested weather and public GitHub events independently, then compare available Codex usage against local reports. Check empty states without network permission or local data.

Test both edges, all alignments, reserved space, auto-hide, edge reveal, narrow overflow, screen filtering and moving windows across displays. Disconnect a monitor. Enter and leave fullscreen and windowed games. Keep controls reachable and restore previous placement without stealing focus.

Exercise the ordinary window, full screen and the opt-in overlay separately. Confirm empty gaps pass input through, Explorer remains accessible and the primary widgets stay on their own monitor. Check a modal panel cannot lose keyboard control to another bar. Verify Ctrl + Alt + Shift + G, F11, display loss and normal exit. Confirm the overlay refuses entry when the recovery chord is unavailable.

## Panels and playback

Pair with [M07](../crates/ui/README.md). Compare `panels.js`, `extras.js`, `player.js`, `player.css`, `events.js` and `dock.js`.

### F08 · Home

Open from artwork and clock. Toggle player, timer, Stash, To-do, Notifications and calendar independently. Start, pause, resume and cancel a focus timer. Verify expiry once after sleep. Add, complete and remove tasks. Empty or disabled tabs must leave valid navigation.

### F09 · Media

Check artwork, scrolling title, artist, previous, play, pause, next, position, seek and the vertical volume slider on speaker hover. Test mute and restore. The HTML offers silent examples and selected local audio. Verify Spotify and Firefox separately and together using supported Windows sessions. Disable unsupported live seeking. Disconnect a player during a command. Never redirect player volume to another session or master volume. Discord is an ordinary launcher only.

### F10 · Quick Settings

Open by status icons or Ctrl + period. Check Wi-Fi, Bluetooth, sound output, master volume, brightness, power mode, Night light, Focus, colour picker, Mixer, Airplane, Snip, Timer, power and tray pins. Mixer replaces the HTML Cast shortcut at the user's request. Verify real device state after a request. Denied or unsupported actions must stay visibly unavailable or open the appropriate Windows page.

### F11 · Stash and annotation

Use Ctrl + Shift + Y. Search, filter text, pictures, files and colours, inspect, keep, remove and clear items. Import a picture, annotate, clear and save a copy. Cancel an import without altering existing content. The preview screenshot uses wallpaper. Any native capture requires explicit action. No automatic clipboard collection.

### F12 · Alerts and competing states

Trigger overlapping notifications, screenshot feedback, volume changes, countdown and playback. Check that priority order and the return to the underlying state. Test duration, Do not disturb, pill visibility and dismissal. The preview can show a separate banner. Distinguish local alerts from permitted Windows notifications. Revoke access and verify external alerts stop.

## Editable desktop

Pair with [M08](../crates/ui/README.md). Compare `widgets.js`, `widgets.css`, `input.js`, `paper.js`, `news.css` and `reader.js`.

### F13 · Edit and restore

Hold for 470 ms to enter edit mode. Movement beyond 7 px before the hold cancels it. Verify jiggle, drag, corner resize, minus, gear, Done and Escape. Restore a removed widget with its settings intact. **Arrange** resets geometry only. Test loss of focus and smaller displays without trapping controls off-screen.

### F14 · Clock

Try Editorial, Digital and Classic, both hour formats, seconds, Text only and Long, Short, Numeric, Weekday and Hidden dates. Verify midnight rollover, time zone change and wake from sleep. Keep the desktop format independent of the bar clock.

### F15 · Calendar

Test Month and Agenda, either week start, adjacent months and leap day. Select the month heading to return to today. Switch UK regions and holiday markers. Check substitute holidays and fixed celebrations. Add an event from a selected date and remove it in Home. Both views must agree. Never imply complete bank holiday coverage outside the available years.

### F16 · Quick access

Try Pill, Rounded and Square. Adjust icon size, spacing, padding, hover zoom and independent animation. Use **+**, Most used, All apps, search and Browse. Reorder, unpin and scroll overflow. Rank Glass launches only. The HTML stores executable and shortcut names only. Native selection must validate the actual target and handle removal safely.

### F17 · News and markets

Open headerless glass news. Set and clear the header. Compare Feature, Grid and List with photos on and off. Check UK, Chelsea, wrestling and technology sections, story navigation, publisher action, Chelsea result history and expandable GBP prices with 24-hour changes. Keep timestamps, tabs and controls legible at low opacity and minimum size.

### F18 · Sources and failures

Start offline. With permission, add or replace a public RSS or Atom source, refresh, remove and restore it. Check feed images, attachments and embedded pictures. Require separate consent for a conversion service or article metadata lookup. Leave a readable headline when images fail. Reject malformed feeds and unsafe destinations. If one source times out, retain its dated results and let successful sections update independently.
