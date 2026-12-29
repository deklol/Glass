# Settings checklist

The checklist follows the historical HTML sidebar. Each box preserves a comparison under [F01–F18](acceptance.md). Record evidence and differences alongside the applicable ID. Examples and browser permissions here describe the reference only. The [desktop guide](../crates/app/README.md) describes current behaviour.

## Current Glass settings

In the desktop app, locate a setting by typing words from its title or description. Use the following checks for native additions alongside the historical cases below.

| Page | What to verify |
| --- | --- |
| **Appearance** | Compare **Custom**, **Cobalt**, **Lagoon**, **Orchid**, **Ember**, **Sage**, **Rose** and **Graphite** in Dark, Light and System modes. Change glass, text and accent colours. A saved override should survive a palette switch. Reset one with its arrow, then use **Reset colours**. Check per-pill tints and the strip tint stay intact. |
| **Appearance → Effect colours** | Give each of the four effects a different hue. Check hovered pill light, Now Playing glow, thumbnail and Alt+Tab selections, and the active app’s indicator independently. Confirm colours persist without re-enabling suppressed effects. Test invalid hex and low-contrast text on both warm and cool backgrounds. |
| **Bar** | Check size, spacing, screen edge, launcher and monitor settings. Follow the link to **Pills** to adjust a single item. |
| **Pills** | For each **Customise** page compare display, visibility, opacity, tint and available shortcuts. Test **None** and restoration on one and two screens. Check shared opacity in **Backgrounds** leaves the saved values intact. |
| **Pills → Copy template** | [Create a pill](pills.md), import the JSON and test its live values and panel action. Reimport the same name, restart, hide and remove it. Reject invalid input without losing existing pills. |
| **Weather** | Enter a town, switch between °C and °F and open the weather panel. Test empty input, refresh and failure with the appropriate network permission. |
| **Accounts** | Verify the illustrated Spotify and Discord guides, connection and revocation. Check the public GitHub username and activity panel separately from software updates. |

## Historical HTML comparison

The labels and order come from `work/src/settings.js`. Keys below refer to `cfg` in `base.js` unless qualified. Defaults refer to a fresh HTML preview. Each range includes both ends and advances by **one displayed unit** unless another step is given. For each range, test both ends, an intermediate value, its live readout and reopening. For each switch and choice, exercise every state, including transitions that hide dependent controls.

## Navigation and shared behaviour · F01–F03

- [ ] `SET-001` Open Settings at **General** by default. **Customise the bar** opens **Bar** directly. Honour links to specific pages.
- [ ] `SET-002` Match the sidebar brand, 19 px mark, 15 px tab icons, selected highlight, matching page heading and independently scrolling navigation and content. In sidebar order the glyphs are `settings`, `brush`, `tiles`, `apps`, `home`, `search`, `bell`, `keyboard`, `bolt`, `globe`, `shield` and `info`.
- [ ] `SET-003` Compare the centred 880 × 620 px page at 100% and its viewport limits. At 680 px wide or less the sidebar changes from 216 to 124 px, rows wrap and ranges take the available width.
- [ ] `SET-004` Switch pages with pointer or keyboard. Restart the page scroll on navigation. Preserve scroll, focus and text selection on refresh where possible. Compare transitions with the M01–M05 motion cases.
- [ ] `SET-005` Give switches their accessible name and checked state. Show the selected segment, slider unit and keyboard focus. Test Tab and Shift+Tab in both directions.
- [ ] `SET-006` **Close settings** and Escape return focus to the opener if it still exists. An outside click dismisses the panel without reclaiming focus. Check reopening.
- [ ] `SET-007` Apply edits immediately. Reopen after restart and verify individual values. Exercise failed storage and invalid preferences separately. The preview reports a session fallback on write failure.

## General · F01–F03, F07

### Basics

- [ ] `SET-008` **What to call you** · `name`. The desktop starts without a preset nickname. **Your name** placeholder, 36 characters maximum. Check Start’s initial and name, clear the field and verify Windows identity fallback. The idle greeting belongs to the historical preview.
- [ ] `SET-009` **Interface size** · `scale`, 75–130%, default 100%. Scale bar and menus within available space.
- [ ] `SET-010` **Clock** · `clock`. **12 h** by default or **24 h**. The desktop clock has its own format.
- [ ] `SET-011` **Week starts on Monday** · `monday`, on. Switch both Home and desktop calendars to Sunday when off.

### Preview

- [ ] `SET-012` **Preview controls** · `showTools`, on. Hide the toolbar, then recover it with F1.
- [ ] `SET-013` **Gaming mode** · `game`, off. Open **Choose modules** and select pills and desktop widgets. Compare selected visibility in the preview and during a fullscreen application.
- [ ] `SET-014` **Fullscreen layout** → **Preview**. Close Settings, hide preview tools and show **Full-screen game preview**. Click or press Esc to return. Test actual process lifetime under ADD-021–023.
- [ ] `SET-015` **Return to the desktop** → **Quit preview**. Leave editing, pause audio and hide the preview except for the wallpaper and reopen button. Reopen and check bar arrival. Windows stays unchanged.

### Layout

- [ ] `SET-016` **Start over** → **Reset layout**. Restore both the shared preset keys listed under Bar and `order`, `accent`, `style`, `speed`, `theme`, `blur`, `tint`, `background`, `position`, `hide`, `widgets`, `animate`, `unifiedOpacity`, `sharedOpacity` and `pillOpacity`. Preserve notes, pins, `desktops`, chosen wallpaper, tray selection and unrelated preferences. Check the tray after resetting its position in `order`.

## Appearance · F02, F09

### Glass

- [ ] `SET-017` **Pill and widget opacity** → **Backgrounds**. Open the dedicated page.
- [ ] `SET-018` **Theme** · `theme`. **Dark** by default, **Light** or **System**. Follow system changes only in System mode.
- [ ] `SET-019` **Background** · `background`. **Live** by default, **Wallpaper** or **Solid**. Wallpaper removes the live pill filter. Solid sets base tint to full and blur to zero. Keep manual opacity overrides.
- [ ] `SET-020` **Tint** · `tint`, 30–95%, default 58%. Compare inherited pill opacity under all three backgrounds.
- [ ] `SET-021` **Backdrop blur** · `blur`, 0–54 px, default 28 px. Restore the saved setting after leaving Solid.
- [ ] `SET-022` **Drop shadow strength** · `shadow`, 0–140%, default 65%. Check inherited shadows, independent widget values and the light theme’s 0.55 shadow factor.
- [ ] `SET-023` **Accent colour** · `accent`. Test all six swatches in order, `#f4b489` by default, `#ff8ca0`, `#c0a6ff`, `#87cbff`, `#61dfc2` and `#e4ce88`. Highlight the matching value.
- [ ] `SET-024` **Custom colour** · `accent`. Pick an arbitrary colour, reopen, then return to a swatch.

### Motion

- [ ] `SET-025` **Character** · `style`. **Springy** by default or **Calm**. Check damping and suppressed flourishes.
- [ ] `SET-026` **Speed** · `speed`. **Relaxed** 0.72×, **Normal** 1× by default, **Snappy** 1.4×.
- [ ] `SET-027` **Animations** · `animate`, on. Honour reduced motion even when enabled and display **Reduced motion is enabled on this device** when applicable. Check **Rotate live window previews** separately. It starts off, requires animation and a supported GPU, and only streams the window being dragged.
- [ ] `SET-028` **Scroll long titles** · `scrollTitle`, on. Compare fitting and overflowing titles in both media layouts. **Title scroll speed** · `scrollSpeed`, 10–60 logical pixels per second, default 24. Hide the slider when scrolling is off. Check reset and persistence.
- [ ] `SET-029` **Colour from the album cover** · `album`, on. Check pill and Home card tint. The preview uses preset artwork colours with accent fallback. Actual artwork sampling needs separate proof.
- [ ] `SET-030` **Bar arrival** → **Replay**. Close Settings, withdraw the bar and reveal it near the pointer after the motion-adjusted 350 ms delay.

### Wallpaper

- [ ] `SET-031` **Ronda** · `wallpaper` index 0, default. Select the thumbnail and verify its highlight.
- [ ] `SET-032` **Dawn** · index 1. Check the wallpaper and bar thumbnail.
- [ ] `SET-033` **Glow** · index 2. Check the wallpaper and bar thumbnail.
- [ ] `SET-034` **Bloom** · index 3. Check the wallpaper and bar thumbnail.
- [ ] `SET-035` **Browse…**. Select a local PNG, JPEG or WebP for this session. Cancel or reject other types without replacing the image. Recover Ronda when the stored index has no image. Leave Windows wallpaper alone.

## Backgrounds · F02, F13–F17

### Background opacity

- [ ] `SET-036` **Use one opacity for all** · `unifiedOpacity`, off. Enabling it disables every individual slider and reset arrow while retaining their displayed values. Disabling it restores individual rendering, including **Text only**.
- [ ] `SET-037` **All pills and widgets** · `sharedOpacity`, 0–100%, default 58%. Show only when enabled. Apply immediately to both groups and to surfaces restored later.
- [ ] `SET-038` Check 0% globally and per surface. Remove backing, blur, rim, colour filter and shadow. Retain controls, focus, text, artwork, flyouts and the news contrast backing. Restore the prior shadow when opacity rises.

### Taskbar pills

For **each** row test the named opacity slider, 0–100%, step 1%, and its **Use theme opacity for …** reset arrow. An empty `pillOpacity` map is the default. Reset deletes only that override. Live inherits `tint`, Wallpaper rounds 45 plus 0.55 times `tint`, Solid inherits 100%. With the default tint these are 58%, 77% and 100%.

- [ ] `SET-039` Follow `order`, including when a narrow viewport temporarily hides an island. Check reordering, removal and re-adding without losing an override. The first seven rows below give the initial order.
- [ ] `SET-040` **Memory** · `pillOpacity.memory`.
- [ ] `SET-041` **Processor** · `pillOpacity.cpu`.
- [ ] `SET-042` **Disks** · `pillOpacity.disk`.
- [ ] `SET-043` **Network** · `pillOpacity.network`.
- [ ] `SET-044` **App launcher** · `pillOpacity.apps`.
- [ ] `SET-045` **Media and alerts** · `pillOpacity.pill`.
- [ ] `SET-046` **Clock and status** · `pillOpacity.status`.
- [ ] `SET-047` **Tray icons** · `pillOpacity.tray`, only with a tray entry in `order` and at least one selected icon.
- [ ] `SET-048` **AI limits** · `pillOpacity.ai`, when added.
- [ ] `SET-049` **GitHub** · `pillOpacity.github`, when added.
- [ ] `SET-050` **Screen time** · `pillOpacity.screen`, when added.
- [ ] `SET-051` **Wallpaper** · `pillOpacity.wallpaper`, when added.
- [ ] `SET-052` **Weather** · `pillOpacity.weather`, when added.

### Desktop widgets

Keep all four opacity rows in this order, including removed widgets. Each slider spans 0–100% in 1% steps. Test **Restore default opacity for …** separately on each row.

- [ ] `SET-053` **Time and date** · `desktops.clock.opacity`, 62%. When `desktops.clock.textOnly` is on, show 0%. Editing or resetting this row clears **Text only**.
- [ ] `SET-054` **Calendar** · `desktops.calendar.opacity`, 66%.
- [ ] `SET-055` **Quick access** · `desktops.quick.opacity`, 58%.
- [ ] `SET-056` **News** · `desktops.paper.opacity`, 76%. Check contrast again after reset.

### Linked widget controls

The individual **Drop shadow** sliders live in each widget’s **Appearance** editor. Test 0–140%, step 1%, for every row. An unset value follows `shadow`, initially 65%. **Use the global drop shadow** clears the local value. At zero effective background opacity disable both shadow controls and retain the value.

- [ ] `SET-057` **Time and date** · `desktops.clock.shadow`. Include **Text only** with the global opacity override on and off.
- [ ] `SET-058` **Calendar** · `desktops.calendar.shadow`.
- [ ] `SET-059` **Quick access** · `desktops.quick.shadow`.
- [ ] `SET-060` **News** · `desktops.paper.shadow`.
- [ ] `SET-061` With shared opacity active, each editor replaces its **Background** slider with **Manage**, shows the global percentage and opens **Backgrounds**. Switching back restores the local slider.

## Bar · F02–F04, F07

### Layout

Both **Style presets** restore `size`, `equal`, `padding`, `spacing`, `iconSize`, `slot`, `edge`, `radius`, `pillHeight`, `startIcon`, `align`, `scale`, `zoom`, `pillWidth`, `shadow` and `uniform` to their stated defaults before applying preset differences.

- [ ] `SET-062` **Equal heights** preset. Recover the 44 px aligned layout and Windows mark. Keep group order, theme and per-surface opacity.
- [ ] `SET-063` **Original** preset. Set 40 px bar, separate 46 px media pill, 100% shadow and **Four dots**.
- [ ] `SET-064` **Start button** · `startIcon`. **Windows** by default or **Four dots**. Compare the Start mark, sidebar and About logo.
- [ ] `SET-065` **Screen edge** · `position`. **Top** or **Bottom** by default. Reverse panel and volume flyout placement.
- [ ] `SET-066` **Alignment** · `align`. **Left**, **Centre** by default, **Right**. Move the full group. Drag islands separately to change their order.
- [ ] `SET-067` **Floating panels** · `floating`, off. Keep icons still when enabled. Compare anchored panel reflow when off. Metric panels already float.
- [ ] `SET-068` **Hide by itself** · `hide`. **Never** by default, **When in the way** for a visible maximised preview window, or **Always**. Check the 700 ms delay, edge reveal, open menu, open panel, hover and drag.
- [ ] `SET-069` **Keep space for the bar** · `reserve`, on. Only show for Never. Check maximised preview windows at both edges. Real work area reservation is unverified.

### Pill sizes

- [ ] `SET-070` **Equal heights** · `equal`, on. Align every group and retain the independent height while hidden.
- [ ] `SET-071` **All heights** · `size`, 32–72 px, default 44 px, with equal heights on.
- [ ] `SET-072` **Bar height** · `size`, same range and default, with equal heights off.
- [ ] `SET-073` **Media pill height** · `pillHeight`, 32–86 px, default 46 px, only when unequal. Check the 62 px minimum applied during fitting with an active alert.
- [ ] `SET-074` **Media pill width** · `pillWidth`, 0–460 px in **5 px** steps. Default 0 displays **Auto**. Compare the requested value with CSS bounds of 98–440 px and the 215 px player minimum. Record clipping or inaccessible controls.
- [ ] `SET-075` **Horizontal padding** · `padding`, 2–32 px, default 10 px.
- [ ] `SET-076` **Gap between pills** · `spacing`, 0–34 px, default 8 px.
- [ ] `SET-077` **Distance from edge** · `edge`, 0–54 px, default 8 px.
- [ ] `SET-078` **Corner radius** · `radius`, 0–38 px, default 24 px.
- [ ] `SET-079` **Equal meter widths** · `uniform`, off. Toggle Memory, Processor, Disks and Network together. Restore individual `widgets` widths or automatic fitting when off.
- [ ] `SET-080` **Meter width** · `units`, 132–232 px, default 154 px. Show only when uniform.

### Apps

- [ ] `SET-081` **App icon size** · `iconSize`, 16–44 px, default 26 px. Raising it can increase bar height to icon size plus 4 px. Reducing bar height caps icons at height minus 4 px. Check both readouts.
- [ ] `SET-082` **Icon spacing** · `slot`, 26–72 px, default 42 px centre to centre. Effective spacing is at least icon size plus 5 px.
- [ ] `SET-083` **Magnify icons** · `magnify`, on. Test with motion enabled and suppressed.
- [ ] `SET-084` **Magnification** · `zoom`, 105–170%, default 140%. Show only when magnification is enabled.
- [ ] `SET-085` **Show names while pointing** · `labels`, on. Check Start and inactive app tooltips. Running window previews remain available.
- [ ] `SET-086` **Middle-click to close an app** · `middle`, off. Middle-click switches to a preview app by default and closes it when on.
- [ ] `SET-087` **Tray icons** → **Choose**. Open Quick settings at **Tray**. `tray` starts empty. Selecting an icon adds the group to `order` if absent. Deselecting the last hides it.
- [ ] `SET-088` **Hidden apps** → **Show all**. Only when `hidden` has entries. Clear the list without repinning previously hidden apps.

### Monitors

- [ ] `SET-089` **On every screen** · `both`, on. The preview simulates monitors in one tab. Turning this off shows all running apps.
- [ ] `SET-090` **Preview** · `role`. **First screen** by default or **Second screen**. Show only when both screens are enabled.
- [ ] `SET-091` **Open apps** · `screenMode`. **All** by default, **All on main** or **Only its own**. Test moving a running app. All on main filters only the second screen. Keep pins visible. Real display changes need separate evidence.

### Islands

Each switch has the accessible name **Show** followed by its label. Check membership in `order`. Removing an island removes its opacity row. Adding one appends it. Apps, Home, Clock and status and Tray icons have no switch here.

- [ ] `SET-092` **Memory** · `memory`, on. Recorded percentage and GB.
- [ ] `SET-093` **Processor** · `cpu`, on. Recorded percentage and graph.
- [ ] `SET-094` **Disks** · `disk`, on. Recorded capacity meter.
- [ ] `SET-095` **Network** · `network`, on. Recorded download and upload rates.
- [ ] `SET-096` **AI limits** · `ai`, off. Example plans.
- [ ] `SET-097` **GitHub** · `github`, off. Example contributions.
- [ ] `SET-098` **Screen time** · `screen`, off. Elapsed preview time.
- [ ] `SET-099` **Wallpaper** · `wallpaper`, off. Current image thumbnail.
- [ ] `SET-100` **Weather** · `weather`, off. Example temperature.
- [ ] `SET-101` **Disks** selector · `disk`. **Free space** in GB by default or **Used** as a percentage. The selector remains available when the island is hidden.

## Home panel · F08–F12

### Shown in Home

- [ ] `SET-102` **Music** · `media`, on. Show the Home player and media pill. Disabling it reveals the greeting when no higher priority content is active.
- [ ] `SET-103` **Timer** · `timer`, on. Verify visibility independently of a running countdown.
- [ ] `SET-104` **Timer length** · `focus`, 1–120 min, default 25 min. Keep the slider visible with Timer off. The separate Home entry accepts 1–999 min.
- [ ] `SET-105` **Stash** · `stash`, on. Toggle the Home tab.
- [ ] `SET-106` **To-do** · `tasks`, on. Toggle the task tab without deleting tasks.
- [ ] `SET-107` **Notifications** · `notifications`, on. Toggle the history tab independently of pill alerts. Check all three tabs hidden together.
- [ ] `SET-108` **Calendar** · `calendar`, on. Test hiding Home’s calendar and entering it from a desktop date.

### Player

- [ ] `SET-109` **Spotify controls** · `spotify`, on. With Music enabled compare artwork, title, artist, transport and speaker against the compact alternative. Test the hover volume slider, `playerVolume`, 0–100%, default 76%. Playback uses samples or local audio. Live sessions remain unverified.
- [ ] `SET-110` **Local audio** → **Choose file**. Replace the silent example with an audio file for this session. Exercise cancel, inaccessible or unsupported media and playback failure.
- [ ] `SET-111` **Open Home** → **Open**. Verify the selected cards, tabs and empty state.

## Start and search · F05

### Search

- [ ] `SET-112` **Search preview pictures** · `files`, on. Search the four built-in wallpaper filenames. Selecting a result applies the picture. No filesystem scan occurs.
- [ ] `SET-113` **Recent apps** · `recent`, on. Show up to four distinct entries from `recentApps`, initially four examples. Keep the latest eight in history. Hiding the section leaves history intact.
- [ ] `SET-114` **All apps** · `allApps`, on. Toggle the installed examples and locally added names in the unfiltered list.
- [ ] `SET-115` **Start menu** → **Open Start**. Test right-click pinning and removal from Start.
- [ ] `SET-116` **Recent app history** → **Clear**. Empty `recentApps` only. Show **Preview history cleared**. Reopen an app and verify the new entry.

## Notifications · F12

### In the pill

- [ ] `SET-117` **Do not disturb** · `quiet`, off. The preview still logs notifications and shows a banner when on. Flag this behaviour for native review.
- [ ] `SET-118` **Show in the pill** · `inPill`, on. Switching off routes alerts to a banner. Check both values with Do not disturb.
- [ ] `SET-119` **Shown for** · `seconds`, 2–15 sec, default 5 sec. Check expiry and replacement by another alert.
- [ ] `SET-120` **Notification** → **Test**. Close Settings and add a preview notification. Open Home from the alert and check history.
- [ ] `SET-121` **Screenshot** → **Test flight**. Animate the wallpaper into the pill and add it to the temporary stash. The sample lasts the configured interval plus 560 ms and bypasses the alert switches. No screen capture occurs.

## Shortcuts · F01, F05, F06, F10, F11

### Native shortcuts

- [ ] `SET-122` **Start and search** · `startKey`, on. **Ctrl + /**.
- [ ] `SET-123` **Use Glass for Alt + Tab** · `altKey`, on by default. Hold Alt and tap Tab or Shift + Tab. Release Alt to choose. Disable it for the Windows switcher. Verify a saved opt-out survives migration of both old `globalSwitch` values. Invalid settings must leave the shortcut to Windows.
- [ ] `SET-124` **Quick settings** · `quickKey`, on. **Ctrl + .**.
- [ ] `SET-125` **Preview stash** · `clipsKey`, on. **Ctrl + Shift + Y**.
- [ ] `SET-126` **Close** · **Esc**, fixed. Check dismissal order with a menu over a panel.
- [ ] `SET-127` **Preview controls** · **F1**, fixed. Restore the toolbar and persist `showTools`.
- [ ] `SET-128` Disable each shortcut and test its clickable route. Verify startup, game suspension, shutdown and abrupt exit. Check Ctrl + Alt + Shift + G returns to the normal window even with a hidden bar. A conflict on this recovery chord must leave the normal window reachable.

## AI limits · F07

For current builds, compare the two locally reported Codex usage windows and check unavailable values remain blank. Keep the following fixed figures confined to historical reference checks.

### Historical example plans

- [ ] `SET-129` **Numbers** · `aiNumber`. **Left** by default or **Used**. Check the percentage complement in the flyout and bar rings.
- [ ] `SET-130` **On the bar** · `aiDetail`. **Rings** by default or **Text**. Enable the island to compare. Text shows a bolt and the **AI limits** label.
- [ ] `SET-131` **Codex** · fixed example meter, **68% left**.
- [ ] `SET-132` **Claude** · fixed example meter, **43% left**.
- [ ] `SET-133` **T3 Code** · fixed example meter, **84% left**.
- [ ] `SET-134` **View example limits** → **View**. Open the example flyout even with the island off. Verify the three Settings rows stay in remaining units. No account files, API keys or usage history are accessed.

## Weather and accounts in the HTML preview · F07, F08

In current builds use **Settings → Accounts → Step-by-step guide** for [Spotify](accounts.html#spotify) and [Discord](accounts.html#discord). Verify saving a public ID with Enter, connecting, cancelling provider consent, failure messages and disconnecting. Check that credentials stay out of preferences and logs. Weather now has a separate page.

### Historical weather preview

- [ ] `SET-135` **Town** · `themeCity`, default **London**, maximum 36 characters. Change the displayed label and try an empty value. The forecast remains simulated.
- [ ] `SET-136` **Temperature** · `temp`. **°C** by default or **°F**. Check the bar and forecast, initially 14°C or 57°F.
- [ ] `SET-137` **Example forecast** → **Open**. Check **Now** through **+4h** in the offline example.

### Historical account controls

- [ ] `SET-138` **Example contributions** → **GitHub**. Open the sample activity panel without account access.
- [ ] `SET-139` **Local calendar** → **Open Home**. Open Home with its current visibility settings. Check the case where Calendar is hidden.

## Privacy · F03, F07, F11, F18

### This browser

- [ ] `SET-140` **News and market refresh** · **On request**, read-only. Verify the separate refresh action.
- [ ] `SET-141` **Clipboard monitoring** · **Off**, read-only. Check that the sample stash stays separate from the system clipboard.
- [ ] `SET-142` **Settings and lists** · **Local storage** or **This session**, read-only. Force a write failure and compare the reported status with actual persistence.
- [ ] `SET-143` **Temporary stash** → **Clear**. Empty `state.clips`, including kept samples. Show **Preview stash cleared**.
- [ ] `SET-144` **Temporary windows** → **Close all**. Close preview windows only. Keep actual applications untouched.
- [ ] `SET-145` Check the disclosure of capture time for recorded meters, browser clock and timers, tab-local audio and images, and absence of Windows permissions in the preview. Reassess each statement for the native build.

## About · F01

- [ ] `SET-146` Match the 46 px mark, product heading and **Offline desktop preview** subtitle. Use the current product identity for native builds.

### About this build

- [ ] `SET-147` **Controls and limits** → **Open guide**. Check navigation to the preview guide.
- [ ] `SET-148` **Interaction reference** · **Smooth 0.5.0**, read-only provenance label.
- [ ] `SET-149` **Runtime** · **HTML, CSS and JavaScript**, read-only preview description. Report the actual native runtime in Glass.
- [ ] `SET-150` **Automatic updates** · **Off**, read-only. Verify the build’s actual update behaviour.
- [ ] `SET-151` **Exit this preview** → **Quit**. Check the same pause, hide and reopen path as General. Native exit and removal need independent verification.
- [ ] `SET-152` Check the independence and offline disclosure against the shipped build. Label any simulation, unavailable operation or permission requirement explicitly.

## Archived reference files

Use `settings.js` for labels and conditions, `base.js` for initial values and theme inheritance, `events.js` and `input.js` for changes, file pickers, keyboard and reset behaviour. Check `panels.js`, `dock.js`, `windows.js`, `widgets.js`, `extras.js`, `player.js` and `motion.js` for consumers. Compare `page.html`, `glass.css`, `surfaces.css` and `player.css` for layout, accessibility and bounds.
