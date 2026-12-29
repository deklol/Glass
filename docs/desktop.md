# Bar, menus and windows

Each box preserves a comparison against the archived HTML. The reference uses simulated apps, accounts and readings. Use its simulated states only for reference checks. A preview action must never turn into a destructive Windows action by accident. See [Settings](settings.md), [Desktop widgets](widgets.md), [Motion](../crates/ui/README.md) and the [source register](reference.md).

## F01–F03 · Shared behaviour

Sources include `page.html`, `glass.css`, `surfaces.css`, `input.js`, `base.js` and `panels.js`.

- [ ] `BAR-001` Keep wallpaper, widgets, windows, dimmer, edge, taskbar, preview tools, panel, tooltip, menu, status and transient overlays in the reference stacking order.
- [ ] `BAR-002` Preserve toolbar, dialog, button, menu and live status semantics. Confirm accessible names, key activation, hover, press, selected state and visible focus.
- [ ] `BAR-003` Preserve the 2 px inset accent outline, focused input underline, segmented indicators, scrollbar gutters, disabled controls, ellipses and constrained scrolling.
- [ ] `BAR-004` Locate anchored panels against the owner. Quick Settings aligns right, Home uses its pill, metric panels float with a 14 px gap, absent owners fall back to the launcher.
- [ ] `BAR-005` Centre modal surfaces. Keep 8 px horizontal margins, scale panels to fit and constrain height without cutting off actions. Mirror geometry and transform origins on the top edge.
- [ ] `BAR-006` Match widths in logical pixels. Start 640 or 800 during search, Quick 384, Home 456, Settings 880, Guide 544, metric 370, Stash 760, screenshot 720, widget settings 512, app picker 520, story 580 and feeds 620.
- [ ] `BAR-007` Preserve panel expansion, space reservation, sibling offsets, temporary owner hiding, reversal from current geometry and clearing all offsets on exit.
- [ ] `BAR-008` Repeat a panel action to close it, except explicit navigation or Settings. On replacement clear obsolete searches, preserve correct opener, focus the first eligible field, restore focus on close.
- [ ] `BAR-009` Refresh without losing scroll, input selection, current action or insertion position. Cycle Tab and Shift+Tab within a dialog. Enter or Space activates a focused custom button.
- [ ] `BAR-010` Dismiss on outside press. Escape dismisses player flyouts first, then a game preview, menu, panel, edit mode or tooltip in priority order.
- [ ] `BAR-011` Restore controls with F1. The preview strip contains Guide, Edit widgets, Switch windows, Bar settings, enter or exit fullscreen and hide. Retain a recoverable trial mode.
- [ ] `BAR-012` Guide offers Start, Switch, Home, Quick, Stash, bar settings, screenshot, edge reveal and notification demos. Retain the instructions about dragging, audio, feeds, shortcuts and what is simulated.
- [ ] `BAR-013` Fullscreen refusal shows guidance. Quit preview dismisses panels, ends editing and pauses playback. Reopen returns to the desktop and replays entry. Distinguish real application exit.
- [ ] `BAR-014` Game preview hides the tools and applies Gaming mode to selected pills and widgets when enabled. Suppress edge reveal until click or Escape restores the desktop.
- [ ] `BAR-015` Recover settings on reload, with clear feedback if saving fails. Keep session-only media, icons and window identities apart from persisted pins, recents, tasks and calendar data.
- [ ] `BAR-016` At 680 px or below, narrow settings navigation, wrap rows, widen sliders, reduce gaps and fit the tile grid and Home tabs. Check clipped labels and scrollable choices.

## F04 · Bar, launcher and context menus

Sources include `dock.js`, `windows.js`, `events.js`, `input.js` and `glass.css`.

- [ ] `BAR-017` Restore the last layout and the Original preset. Preserve all seven default groups and optional groups independently. See [individual defaults](settings.md).
- [ ] `BAR-018` Enforce equal group height when selected. Independent Home height supports expanded alerts at a minimum of 62 px. Respect Auto width, per-meter width and uniform width.
- [ ] `BAR-019` Mirror the bar vertically. Position left or right with 8 px margins or centre it. Keep the edge reveal zone 6 px deep.
- [ ] `BAR-020` Auto-hide when Always or when a maximised window obstructs the bar. Never hide over an open menu, panel, pointer or drag. Check edge wake, pointer exit and interrupted waits.
- [ ] `BAR-021` Fit to the available width, with a normal minimum scale of 84% or the smaller configured target. Drop optional GitHub, screen, wallpaper, AI, tray and weather first, then network, disk, memory and CPU.
- [ ] `BAR-022` Below 840 px hide Home only if still necessary. Below 540 px use the narrow status treatment. Scroll the launcher horizontally by wheel while keeping Start accessible.
- [ ] `BAR-023` Show Start at 85% of the selected icon size. Compare the Windows mark and four dots. Drag Start to move the whole launcher and a pinned icon to reorder pins.
- [ ] `BAR-024` Append unpinned running apps without duplicates. Exclude hidden and missing targets. Keep running and current indicators in sync after close, minimise, restore, movement and filtering.
- [ ] `BAR-025` Click to open, bring forward or minimise the active window. Middle-click activates unless middle-click close is enabled. Track recency separately from usage counts.
- [ ] `BAR-026` Right-click the bar for Settings, What is on the bar, Appearance, Switch windows, Stash, Task Manager, Replay entrance and Quit preview. Right-clicking a group adds Pill backgrounds.
- [ ] `BAR-027` Right-click an app for its icon and name, Open, pin or unpin in Start, independent bar pin, Change icon and Hide from the bar. Show Original icon when customised.
- [ ] `BAR-028` Apply a PNG, JPEG or WebP icon consistently on the bar and quick dock. Cancel or reject invalid files without changing the icon. Restore the original.
- [ ] `BAR-029` Offer Move to other screen and Close window for running apps. Restore hidden apps without resurrecting unrelated pins.
- [ ] `BAR-030` Right-click Start or Power for Lock, Sleep, Sign out, Restart and Shut down. The HTML demonstration was inert. Unsupervised builds offer **Power settings**. In the installed desktop, check that every action requires separate confirmation and cancel it. Never change a live session as part of a visual check.
- [ ] `BAR-031` Right-click tray icons for pin, open and close preview. Right-click widgets for customisation. Preserve normal text editing menus.
- [ ] `BAR-032` Clamp 224 px context menus to the viewport, open on the correct side and scroll if taller than 90% of the available space.
- [ ] `BAR-033` Start drag after 9 px on a group, 5 on an app, 14 on a thumbnail, 3 on a window and 6 on a fast pin. Reorder at sibling midpoints and retain only eligible pins.
- [ ] `BAR-034` Check drop, cancellation, focus loss, ghost cleanup, click suppression and persistence. Grabbing transport controls or a player slider must not move a group.

## F05 · Start and search

- [ ] `BAR-035` Open via Start, Guide or Ctrl + /. Keep the browser shortcut distinct from operating system Start.
- [ ] `BAR-036` Show Pinned when nonempty, Recent when enabled and All apps when enabled. Use six tile columns or four in narrow mode, 37 px icons and the same ordering.
- [ ] `BAR-037` Retain up to eight recent launches. Show four distinct items with titles. Clear history separately. Include user-added targets in All apps.
- [ ] `BAR-038` Check the profile, File Explorer, Settings and Power footer. The preview profile opens General settings. On the desktop, verify nickname precedence, fallback to the Windows name, a neutral account icon if neither exists, and the Windows account settings action.
- [ ] `BAR-039` Focus search on entry. Clear query and selection together. Match apps, custom entries, optional picture names and all 12 Settings pages without case sensitivity.
- [ ] `BAR-040` Accept signed decimal arithmetic with plus, minus, multiply or divide. Prioritise the result, handle division by zero and show the result banner without evaluating arbitrary input.
- [ ] `BAR-041` Recognise `timer N` with one to three digits. Prioritise that result, start the timer and close Start.
- [ ] `BAR-042` Show a scrollable result list and details with icon, name and Open. Offer both pin actions for apps. Keep the empty state and restore the normal list when cleared.
- [ ] `BAR-043` Use arrow keys to change the selected result, clamp selection and scroll into view. Enter activates the selected action. Verify a target vanishing during a search.

## F06 · Window switching and previews

- [ ] `BAR-044` Show a running window preview with title, icon, close action and 264 px container. For inactive apps or Start show labels when enabled. Keep previews open across the pointer gap and suppress during drags, panels or menus.
- [ ] `BAR-045` Clamp the tip horizontally, flip it below the anchor near the upper edge and dismiss on pointer departure. Include Spotify transport where present.
- [ ] `BAR-046` Activate a thumbnail or drag it onto the desktop. Clamp the dropped window with its header reachable. Check loss of target and activation refusal.
- [ ] `BAR-047` Compare the Explorer, terminal, Firefox, player, chat and generic reference thumbnails against actual window content or a labelled fallback. The demo uses mock images and titles.
- [ ] `BAR-048` Preserve frontmost order, active app, minimisation, maximisation, restore, header drag, close and Switch. The demo footer identifies the simulated screen and has player controls where applicable.
- [ ] `BAR-049` Alt+Tab opens Glass from another app while running, in either host mode. Hold Alt to cycle, use Shift to reverse, release Alt to activate or Escape to cancel. Keep the Switch action. Verify Ctrl+Space stays free, Ctrl+Alt+Tab goes to Windows and a closed or disabled Glass leaves native switching intact. Use only the current virtual desktop.
- [ ] `BAR-050` Default to the second most recent window when available. Reverse entry starts at the end. Repeated cycling wraps in both directions.
- [ ] `BAR-051` Render a dimmed background and tiles with icon, title, number, close button, thumbnail, selection outline and empty state. Width follows window count from 360 to 1020 px. Use three columns or two below 610 px.
- [ ] `BAR-052` Filter by name and title with printable text, remove characters with Backspace, reset selection on changes and keep the selected card in view.
- [ ] `BAR-053` Navigate by Tab, Shift+Tab and all arrows including one-row vertical jumps. Choose with Enter, 1–9 or click. Delete or the tile close button closes only the chosen window.
- [ ] `BAR-054` Clamp selection after closure, handle an empty result and Escape without changing foreground application. Recheck identity if a window disappears during input.

## F07 · Status, statistics and optional groups

- [ ] `BAR-055` Memory uses a 24 px ring with the memory glyph, rounded percentage and one decimal of occupied GB. The floating sheet includes a 64 px ring, percentage and used versus total.
- [ ] `BAR-056` CPU shows icon, percentage and a 52 × 18 trend. Its detail includes CPU identity and a 320 × 84 history. Use consistent samples and handle an empty history.
- [ ] `BAR-057` Disks shows the primary drive, free GB or percentage used. Use a warning colour below 10% free. List drives with 36 px rings and free versus total storage.
- [ ] `BAR-058` Network distinguishes download and upload with arrows, KB/s and MB/s. Display separate 318 × 60 histories. Account for resets, disconnected adapters and a missing first sample.
- [ ] `BAR-059` Preserve meter title and Settings routing to Bar or AI limits. The replay caption and disk snapshot time describe HTML fixtures only. Distinguish stale, unavailable and live native sources.
- [ ] `BAR-060` Screen time includes a session clock and detail. Wallpaper shows a thumbnail, selection grid and local picture choice. Check custom image cancellation and missing pictures on reload.
- [ ] `BAR-061` The HTML weather example shows an icon and temperature plus city, condition and five hourly columns. Compare °C and °F. On the desktop verify a manual town refresh, missing location, unit changes and provider errors.
- [ ] `BAR-062` The HTML used three example plans and a 126-cell contribution grid. On the desktop, compare rings, text and remaining or used values with local Codex reports. Check GitHub’s returned public events only. Missing data must never generate activity or usage.
- [ ] `BAR-063` Status comprises connectivity and speaker actions for Quick Settings plus a separate short UK date and 12 or 24 hour clock action for Home.
- [ ] `BAR-064` Compare all, per-screen and all-on-main filtering on both screen roles. Preserve pinned launchers on both and filter running state by role. Refit after display loss, resize or DPI change.
