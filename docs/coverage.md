# Implementation coverage through DEV105

> **Historical snapshot.** Paths, example data, counts and trial outcomes below describe the builds reviewed through DEV105. For example, `examples.rs` has since been replaced by `insights.rs` and `insights/`. The [application guide](../crates/app/README.md) covers current identity, power, clipboard and account behaviour. Check [release and recovery](../packaging/README.md) for installation status. This report records no subsequent pass or failure.

> **Later account behaviour, outside this snapshot.** Installed Glass can renew [Spotify](accounts.html#spotify) access after a user connects. A Windows user-protected refresh token in package LocalCache enables renewal without a browser. Trials and unavailable storage mean session-only access. [Discord](accounts.html#discord) uses a saved application ID and opt-in to request silent desktop approval without saving a Discord token. Check restart, offline service, account changes, revoked grants, disconnect and unlink separately. No live reconnection result is claimed here.

## Desktop controls and checks

* Desktop windows share a renderer and animation templates while keeping separate visual trees and input regions. Windows supplies the desktop background. Glass loads its preview picture on demand for the gallery, preview screenshot, wallpaper pill or windowed mode. Timer ticks update the digits and ring without restarting the pill entrance.

* Open Settings and use **Ctrl+F**. Search looks across visible settings pages, headings, hints, choices and labels. Results operate on the same preferences as the original page. **Esc** clears a search first.
* In **Bar**, choose which pills appear under **Islands**. **Show pills on** offers All, Primary or Secondary while both screens are available. On a single screen the full enabled set remains available.
* **Bar → Taskbar glass** colours the wallpaper strip reserved by Windows. The strip appears independently on each screen when an app fills its work area. A full-screen client gets the entire monitor, including the taskbar's pointer targets. Glass listens for placement changes and rechecks the window list periodically. Choose a tint with the colour picker or a six-digit hex code. Blur and tint strength are independent. The two Alt+Tab sliders in Appearance scale the theme's blur and tint just for the switcher.
* **Horizontal padding** defaults to 20 DIP. Numeric pills reserve room for their display format, so live readings can change without moving neighbouring buttons. Memory and disk fields account for device capacity. Longer network rates use space inside the pill. **Equal meter widths** and a manual media width still override automatic sizing. On constrained widths, buttons retain their hit areas.
* Newspaper height is a maximum. The visible surface and controls shrink together when the story list is short or a price or score row is unavailable. The saved height remains available if data returns.
* **Story photos** can reopen offline. **Refresh public feeds → Refresh now** populates the cache for a previously text-only edition. Glass keeps up to 8 MB in `news-photos.cache` beside preferences, prioritising the front page. A supervised reload transfers this disposable file to the new trial. Imported pictures stay out of the cache. A failed image request can retain the last picture for the same source and article unless the publisher specifies a different image. Switching off Story photos hides them and stops further photo requests. A missing or damaged cache leaves the saved headlines readable.
* Search for **Audio glow intensity** or **Now Playing**. The slider controls brightness from 0–100%, default 80%. Sound intensity changes both brightness and how far the light spreads into the pill. Two cached layers apply 80% of each change on the first frame and ease the remainder over 16 ms. If no fresh level arrives, the glow holds until 90 ms and fades over 160 ms. Reduced motion, Calm, zero intensity and transparent media backgrounds suppress the effect.
* **Analyse bass, mids and treble** is off by default. When enabled with a visible glow, one event-driven WASAPI worker follows energy in 10 ms windows with crossovers at 200 Hz and 3 kHz. Audibility is checked before bass weighting so quiet dialogue stays visible. Bass leads. Mids and treble contribute a softer glow. A detected hit can add an accent, but sustained notes stay visible and new hits need no tempo lock. Meter mode follows scalar peaks.
* **Prefer Now Playing for audio glow** targets the identified playing app and its child processes. A player that cannot be isolated stays quiet. During a Discord voice call, idle or paused media disables both the Now Playing meter and its analysis stream until playback resumes. The player must report playback to Glass. This also applies between speaking events and when the Discord pill is hidden on one monitor. Outside a call, idle playback can use the fallback again. Where fallback is allowed, three-band analysis excludes the linked Discord desktop process tree. If Glass cannot verify that tree or open the filtered stream, it uses separate Windows playback session meters on the default render device. Unidentified sessions are skipped. The desktop app filter cannot isolate a Discord tab from other tabs in the same browser. No microphone, recording or audio transfer is involved.
* The Discord voice pill uses its own green response with the same intensity, feathering and reduced-motion rules. The linked desktop app identifies remote speakers, excluding yourself, locally muted participants and zero-volume users. Deafening disables the light. Glass uses the Discord session peak while someone is speaking. If a separate headset leaves no meter on the default device, the speaking event provides a soft light. A measured zero stays dark. Hidden pills never redirect a level to another pill.
* Run `cargo test --frozen -p glass-platform --lib trial_glow_ -- --ignored --nocapture --test-threads=1` on Windows with a hardware graphics device. The pixel test uses only its private composition visual and generated samples. It checks the edge and inner light at 50% and 80% brightness through missed updates, silence, a stalled source and recovery during a fade. A synthetic sequence covers percussion, speech-like harmonics and consonants before and after an impact. Its timings include test scheduling and GPU readback. They do not measure speaker or display latency.
* Media transport and app volume controls on the desktop bar request nonactivating clicks. Verify that a full-screen app remains foreground before and after a physical click. Hover now reconciles missed pointer messages and rechecks launcher targets after reflow.
* The ChatGPT pill follows the packaged desktop process, even when the main window is minimized. Select a thread for its title and opening preview. The checkmark returns to automatic selection and the arrow opens a thread. The local CLI supplies recent thread metadata and available Codex usage windows. With live status enabled, Glass checks once when the app starts. Optional timed updates are under **AI limits**. The isolated CLI cannot reliably report desktop turns or latest assistant replies. The separate example plans remain examples.

### Optional Codex status bridge

The user-level command hooks run a short-lived local helper after review in Codex. Each invocation can receive sensitive event data on stdin. Only two validated UUIDs and a start, stop or interrupt code reach the session-local queue. The helper never starts Glass or sends prompts. No status event is a command to open or activate anything. Missing events, very large inputs, queue overflow, delayed delivery or multiple clients can leave status unavailable. A start describes work in progress, without visibility into a model's reasoning. The activity timeout is 15 minutes.

The Settings toggle controls the receiver. Disabling the three hooks in Codex also prevents launching the helper. To remove the registration, use `tools/Set-GlassCodexHook.ps1 Remove -Hash <recorded SHA-256>` with the original account and CODEX_HOME. Keep the hash you verified during setup. Removal refuses changed files. Keep any unrelated hooks and Codex preferences. See the [Codex hook reference](https://developers.openai.com/codex/hooks/).

## DEV98 desktop behavior

The supervised test keeps Explorer running. Once Glass covers the monitors, its helper hides the Explorer taskbars and applies the layout's session-only work areas. The supervisor registers fixed top and side appbars with Explorer and compares requests against the incoming layout, excluding Windows work-area feedback. The supervisor checks each requested work area and allows one retry if Windows keeps the original strip or the last confirmed dock height. An unrelated work area ends the claim. If the fixed edges stay the same, a dock height change preserves the original rollback rectangle and goes directly to the new height. The UI signals once after drawing the displays. A private message refreshes the margins of the existing surfaces. The supervisor sends a targeted notification to each eligible maximised window and rechecks it before requesting a resize. A resize request requires the same owner, monitor, outer rectangle and visible frame, with the visible frame equal to the old work area. Full-screen clients are excluded. Windows or the app may refuse the request. It removes its reservations and restores areas still owned by Glass on exit. Right-click the clock or Start and choose **Exit Glass**, or press **Ctrl+Alt+Shift+G**. The helper watches the Glass process and restores the original bars if the child exits. Do not end the helper. This trial has no auto-start or permanent shell registration.

| Area | Decision and limits |
| --- | --- |
| Recovery | Smooth [temporarily uses auto-hide](https://github.com/fursonek/smooth/blob/f8599a83c7216d11eca02cb884f4af203839281f/crates/platform/src/taskbar.rs#L124-L190) and has a [watchdog](https://github.com/fursonek/smooth/blob/f8599a83c7216d11eca02cb884f4af203839281f/crates/shell/src/guard.rs#L19-L65). Glass leaves auto-hide alone and returns control to Explorer after a crash. It does not relaunch a failing app. |
| Alt+Tab | Smooth [intercepts the shortcut](https://github.com/fursonek/smooth/blob/f8599a83c7216d11eca02cb884f4af203839281f/crates/platform/src/keys.rs#L214-L260) and [uses synthetic input during activation](https://github.com/fursonek/smooth/blob/f8599a83c7216d11eca02cb884f4af203839281f/crates/platform/src/util.rs#L255-L266). Glass keeps the process-scoped listener on a refused handoff. When a physical shortcut is released, a refused activation with unchanged foreground can trigger one zero-distance relative mouse event and a validated retry. If the original app keeps focus the selection can remain open for a click. Windows can still reject activation. Game detection hides configured modules without relinquishing Alt+Tab. |
| Switcher and hover | [Smooth's adaptive grid](https://github.com/fursonek/smooth/blob/f8599a83c7216d11eca02cb884f4af203839281f/crates/shell/src/views/switcher.rs#L7-L83) and [grouped hover cards](https://github.com/fursonek/smooth/blob/f8599a83c7216d11eca02cb884f4af203839281f/crates/shell/src/views/widgets.rs#L454-L516) differ from the local HTML. Glass retains the scrolling grid with visible filter and tile controls and one representative preview per launcher item. Inspect live DWM content separately from the fallback label. A minimized, suspended or protected source may not deliver changing frames. |
| Panel placement | The user superseded the generic media origin in `panels.js`. Start owns the launcher, clock actions expand from status, direct tray actions expand from the tray. Restore a keyboard opener only for keyboard or accessibility navigation. |
| Launcher and dock | Convert icon pixels to premultiplied BGRA before upload. Use the same compositor expression and animation for both launchers. Keep separate pointer and zoom values on the desktop and bar surfaces. |
| Mixer | Capitalize the first letter, show application art and offer a separate confirmation. Bind the action to the current audio endpoint, session, process and creation time. The button targets only the audio process, never a process tree. Do not verify on unsaved work. |

## Desktop trial corrections

DEV96 exposed differences that unit checks on the original windowed preview missed. DEV97 exposed icon conversion and shortcut handoff failures in the supervised trial. The cases below take precedence over the earlier windowed inventory. Do not install or run Smooth for comparison. Use the local HTML, upstream source as a read-only reference, and a separately authorised Glass-only test.

| Area | Source comparison and decision | Outstanding Glass-only check |
| --- | --- | --- |
| BAR-001 · Desktop | A single topmost scene placed widgets above apps. `window/surface.rs` moves the widget display lists into a non-activating window behind apps. The widget settings, menus and bar retain their own foreground surface. | Cover half a widget with a resizable window. The covered part must neither paint nor take clicks. Drag the exposed part. Test Show Desktop and multi-display editing. |
| BAR-004–010 · Panels | `panels.js` uses owner-based expansion. Keep the attached edge flush, allow height-only animation and close transient panels on focus loss. | Reverse midway through opening, change tabs and leave Glass during expansion. Check dismissal and restoration of focus. |
| BAR-017–029 · Bar | [Reference bar](https://github.com/fursonek/smooth/blob/main/crates/shell/src/views/bar.rs) uses 40 and 46 DIP heights. Keep the user's 44 DIP equal heights, 8 DIP spacing and 42 DIP slots from `base.js`. In a 48 DIP Windows strip the balanced inset is 2 DIP. The supervised desktop reserves visible bars and reclaims the matching hidden Explorer bottom strip. Auto-hidden docks reserve no lane. | Verify edges on both monitors, icon sharpness, window grouping, launch and both top and bottom placement. Check manual edge spacing with reservation disabled. |
| BAR-049–054 · Alt+Tab | The original run logged a failed open but no precise cause. Separate desktop visibility, foreground change and actual denial. Guard every activation against a different origin or target. | Check quick tap, hold, reverse, Esc, live video, app exit and denial. Inspect `switch.*` events. |
| Home and player | [Home](https://github.com/fursonek/smooth/blob/main/crates/shell/src/views/home.rs) and the HTML use a 456 DIP panel. The expanded view takes the larger native 116 DIP card and 92 DIP art over the smaller HTML card. Spotify opens the requested playlist controls. Other media opens Home and the cover links to the player. Keep the HTML's compact transport and app-only volume. | Use real Spotify, an untimed browser stream and an empty session. Check clipped titles, art contrast, unavailable controls, scrubbing and volume isolation. |
| Quick Settings | [Quick](https://github.com/fursonek/smooth/blob/main/crates/shell/src/views/quick.rs) sizes around its contents. The desktop variant removes example controls, retains the requested mixer and opens supported Windows settings or Snipping Tool. Open apps comes from matched windows. | Check real mixer rows, open Settings and verify the power shortcut opens settings without performing a power operation. |

Known differences remain. The Windows key stays native. Glass does not simulate keystrokes or register an imitation Windows taskbar to receive other apps' notification icons. The Start power menu remains a preview. No permissions for shutdown, sign-out or an installation are implied. See [trial instructions](trials.md) for recovery and [Windows integration](../crates/platform/README.md) for switcher limitations.

## Earlier inventory

The 536 comparisons have source locations. The first live review identified launcher motion, sharpness and layout differences. Recheck the revised implementation. Each range below names the code to inspect and any known difference that affects the comparison. A single range may cover several controls using the same implementation. For observation steps use the original IDs in the feature checklists.

**Source** means a native implementation was located. **Conditional** means behaviour also depends on Windows, a device, an authorised service or data supplied by the user. **Example** identifies deliberately simulated or reference-only behaviour. **Partial** identifies a known difference or missing capability. These labels describe source coverage only.

Paths are relative to `crates/app/src/` unless they begin with `platform/` or `ui/`. Those prefixes refer to `crates/platform/src/` and `crates/ui/src/`.

## Bar and windows

| IDs | Coverage | Source and outstanding comparisons |
| --- | --- | --- |
| BAR-001–003 | Source | `desktop.rs`, `input/access.rs`, `platform/accessibility.rs`, `ui/view.rs`. Per-window automation exposes toolbars, dialogs, menus, live status, focus and validated edits in focused fields. Check names, tab order and display handoff. |
| BAR-004–007 | Source | `panels/mod.rs`, `bar/mod.rs`, `platform/composition/frame.rs`. Check clamping, panel anchors, moving neighbours, both edges and interrupted changes. |
| BAR-008–010 | Source | `input.rs`, `input/fields.rs`, `settings/draft.rs`, `desktop.rs`. Compare pointer and keyboard dismissal, focus return, field selection, modal menus, scroll and cancellation. |
| BAR-011–013 | Source | `panels/guide.rs`, `panels/mod.rs`, `platform/window/fullscreen.rs`. F1 restores controls. F11 requests borderless full screen for this window. Test restore from maximised, refusal, changed DPI and lost displays. Quit preview and Exit Glass are distinct. |
| BAR-014–016 | Source | `desktop.rs`, `gaming.rs`, `settings/storage.rs`, `panels/preferences.rs`. Simulation, scoped visibility, failure banners and compact layout. |
| BAR-017–023 | Source | `bar/mod.rs`, `settings.rs`, `drag.rs`, `input.rs`, `platform/composition.rs`. Presets, uniform heights, edge reveal, overflow and reordering. Check clipping at the smallest slot count. |
| BAR-024–029 | Conditional | `bar/mod.rs`, `desktop/apps.rs`, `panels/menu.rs`, `platform/catalog.rs`, `platform/sources/tasks.rs`. Deduplication uses the app label and prefers foreground. Distinct processes with identical labels can group together. The bar and dock share a catalogue. Check ambiguous names, unsorted additions, identity loss, icon overrides and cross-display moves. |
| BAR-030–034 | Source | `panels/menu.rs`, `drag.rs`, `widgets/input.rs`, `platform/clipboard.rs`. Text menus require an explicit action. Power entries are inert. Test all drag thresholds, cancellation and retention. |
| BAR-035–043 | Source | `panels/start.rs`, `input.rs`, `desktop.rs`. Search, result detail, signed arithmetic, timer, pins, history, keys and footer. Recent history uses actual Glass launches instead of personal example entries. |
| BAR-044–048 | Conditional | `panels/switcher.rs`, `drag.rs`, `desktop/samples.rs`, `platform/thumbnails.rs`. Hover and drag use live DWM images for eligible windows. Check caption and icon fallback, clipped edges, lost sources and independent example controls. |
| BAR-049–054 | Conditional | `panels/switcher.rs`, `desktop/host.rs`, `platform/window/alt_tab.rs`, `platform/window.rs`, `platform/sources/tasks.rs`. Alt+Tab in both host modes. Hold and cycle, Shift reversal, release to commit, Escape to cancel, manual filter and selection. Recheck foreground, owner and current virtual desktop. Test rapid taps, focus refusal, stale targets and Windows restoration on exit. |
| BAR-055–060 | Conditional | `bar/memory.rs`, `panels/metrics.rs`, `platform/sources/meters.rs`, `desktop/wallpaper.rs`. Sample times, hardware readings, counter resets, missing drives, desktop pictures and decoded image sizes need live comparison. |
| BAR-061–062 | Example | `examples.rs`. Forecast, plan usage and contributions have offline example states. No live account or location integration. |
| BAR-063–064 | Conditional | `bar/mod.rs`, `desktop/host.rs`, `platform/window/surface.rs`. The desktop bar supports multiple work areas. Primary widgets and companion bars share observations. Check clocks, action menus, per-display app filters and mixed DPI. |

## Settings

| IDs | Coverage | Source and outstanding comparisons |
| --- | --- | --- |
| SET-001–007 | Source | `panels/preferences.rs`, `input/access.rs`, `settings/storage.rs`. Twelve pages, active controls, accessible labels, Tab traversal across clipped rows, page scroll, persistence and failure notices. |
| SET-008–016 | Source | `settings/schema.rs`, `input.rs`, `panels/guide.rs`. Identity defaults to a placeholder. Compare presets, layout reset, suspension and example windows. |
| SET-017–030 | Source | `settings/schema.rs`, `ui/style.rs`, `platform/files.rs`, `platform/window.rs`. Appearance, native colour dialog and hex entry, speed, reduced motion and feedback. |
| SET-031–035 | Conditional | `panels/walls.rs`, `desktop/wallpaper.rs`, `platform/wallpaper.rs`. Gallery depends on available local files and supported decoders. |
| SET-036–061 | Source | `settings.rs`, `settings/schema.rs`, `widgets/controls.rs`, `ui/view.rs`. Background overrides, tray visibility, restoration of individual values, zero glass and per-widget shadow. |
| SET-062–088 | Source | `bar/mod.rs`, `settings/schema.rs`, `drag.rs`, `desktop/samples.rs`. Bar layout, widths, magnification, sizes, pins and optional spacing for maximised examples. Supervised layout changes apply per monitor. Verify restoration on Windows. |
| SET-089–091 | Conditional | `bar/mod.rs`, `desktop/host.rs`, `platform/window/overlay.rs`, `platform/sources/tasks.rs`. One or all screens with exact monitor identities in desktop mode. The windowed preview retains simulated roles. Verify pins and two distinct secondary displays after moving an app. |
| SET-092–108 | Source | `settings/schema.rs`, `panels/home.rs`, `bar/mod.rs`. Optional groups, visible Home cards, calendar, player and timer controls. |
| SET-109–121 | Conditional | `panels/player.rs`, `panels/start.rs`, `platform/files.rs`, `platform/alerts.rs`. Local player starts at 76%. Real volume is supplied by the selected session. Compare history, alert priority and quiet mode. |
| SET-122–128 | Source | `settings/schema.rs`, `settings/storage.rs`, `platform/window/alt_tab.rs`, `platform/window/overlay.rs`. The altKey preference controls the process-scoped switcher, independent of the emergency overlay return chord. The former globalSwitch value is migrated on load. Check persisted opt-out, pause, conflict, exit and restart. |
| SET-129–139 | Example | `examples.rs`, `settings/schema.rs`. Sample plans, weather and accounts. |
| SET-140–152 | Source | `panels/preferences.rs`, `settings/storage.rs`, `input.rs`. Privacy, resets, session limits, About and separate pause and exit actions. Native disclosures describe this build. |

## Panels and media

| IDs | Coverage | Source and outstanding comparisons |
| --- | --- | --- |
| PAN-001–007 | Source | `panels/home.rs`, `desktop.rs`. Home state, timer, tasks and tab navigation. |
| PAN-008 | Conditional | `panels/home.rs`, `platform/alerts.rs`. Timer and Glass glyphs, authorised Windows app name and source logo with a generic fallback. Verify package identity, consent, logo limits and revocation. No notification body is read. |
| PAN-009–011 | Source | `panels/home.rs`, `widgets/calendar.rs`, `input.rs`. Shared date selection, agenda editing, persistence and timer behaviour. |
| PAN-012–020 | Conditional | `bar/mod.rs`, `panels/mod.rs`, `platform/sources/media.rs`, `platform/sources/audio.rs`. Cover, transport, speaker and vertical slider use one selected target. The 65% recovery default applies to local playback only. Keep a real user's zero volume. |
| PAN-021–024 | Conditional | `platform/files.rs`, `platform/sources/media.rs`, `panels/player.rs`, `panels/switcher.rs`. Explicit local queue of up to 16 items. External players supply metadata and supported actions. Live thumbnails expose transport for recognised Spotify sessions. Firefox supplies its own media session. |
| PAN-025–030 | Example | `panels/quick.rs`, `panels/quick/devices.rs`. The example device tiles and 48% example volume use isolated state. Live device links go to Windows Settings. Brightness and night tint affect the preview. |
| PAN-031–034 | Conditional | `panels/mixer.rs`, `input.rs`, `platform/sources/audio/mixer.rs`, `platform/files.rs`. Two routes open the same mixer. The four example rows have separate saved levels. Live rows depend on eligible sessions. Check picker cancellation and the eight shortcuts. |
| PAN-035–037 | Source | `panels/quick/devices.rs`, `bar/mod.rs`, `panels/menu.rs`, `desktop/samples.rs`. Ten demonstration entries support temporary pins and independent open and close actions. Live actions use identified apps and windows. Third-party private menus remain with the owning app. |
| PAN-038–043 | Source | `panels/home.rs`, `platform/files.rs`. Session Stash, explicit entries, filtering, picture import, deletion, clearing and separate scroll regions. |
| PAN-044–047 | Example | `panels/sketch.rs`, `input.rs`, `bar/mod.rs`. Snip uses the preview picture. Edits retain pixels and vector ink in memory. No arbitrary desktop capture. |
| PAN-048–052 | Source | `desktop.rs`, `input.rs`, `bar/mod.rs`, `platform/composition/transitions.rs`. Priority, timed notices, dismissal, repeated feedback and failure states. |
| PAN-053 | Conditional | `platform/alerts.rs`, `desktop.rs`. Real notification access requires a Windows package capability and explicit consent. No notification bodies are collected. Test denial and revocation independently. |

## Widgets

| IDs | Coverage | Source and outstanding comparisons |
| --- | --- | --- |
| WID-001–012 | Source | `widgets/layout.rs`, `widgets/input.rs`, `platform/window.rs`. Placement, resizing, constraints, touch panning and horizontal wheel input. Test actual touch promotion and scaling. |
| WID-013–027 | Source | `widgets/mod.rs`, `widgets/controls.rs`, `input.rs`. Hold, edit, move, jiggle, remove, restore and exit. Windows move and resize cursors replace browser cursors. |
| WID-028–046 | Source | `widgets/controls.rs`, `widgets/input.rs`, `input/fields.rs`. Appearance, linked defaults, keyboard, help and scrolling. Compare clipped and scaled controls. |
| WID-047–053 | Source | `widgets/mod.rs`, `widgets/controls.rs`, `platform/drawing.rs`. Text clock, styles, date formats and effects. Check locale, rollover, time zone and font metrics. |
| WID-054–068 | Conditional | `widgets/calendar.rs`, `widgets/paper.rs`, `panels/home.rs`. Three UK regions, bounded offline holiday data, imported updates, month and agenda. Date notes enable Home Calendar and request the selected event field. |
| WID-069–072 | Source | `widgets/dock.rs`, `widgets/mod.rs`. Shape, icon size, spacing, padding and narrow-width caps. Compare both sides of 385 px. |
| WID-073 | Source | `widgets/dock.rs`. Six reference labels seed the dock in order. Unresolved entries keep their place without launching an unverified file. |
| WID-074 | Source | `widgets/dock.rs`, `ui/view.rs`, `platform/drawing.rs`. Replacement art bypasses light-theme inversion. |
| WID-075 | Source | `widgets/dock.rs`, `widgets/input.rs`, `input.rs`. Partial visible slots, continuous swipe, wheel fractions and proximity snapping. Verify the plus remains reachable after resizing and with no pins. |
| WID-076–083 | Source | `widgets/dock.rs`, `widgets/input.rs`, `drag.rs`, `input.rs`. Check the lens, pin ordering, cancellation, launch counts and drop recovery. Missing or ambiguous catalogue entries without a matching live window have a named notice and remain draggable. |
| WID-084–090 | Conditional | `widgets/dock.rs`, `platform/catalog.rs`, `platform/files.rs`. Search, launch ranking, browsing and validated local app identities. Sorting uses Unicode lowercase. |
| WID-091–107 | Source | `widgets/paper.rs`, `widgets/paper/render.rs`, `widgets/controls.rs`. Themed newspaper, optional header, contrast backing, navigation, reader and external action disclosure. |
| WID-108–114 | Conditional | `widgets/paper.rs`, `widgets/paper/web.rs`. Scores and markets require an edition or an authorised refresh. |
| WID-115–124 | Conditional | `widgets/paper/web/editor.rs`, `widgets/paper/web/store.rs`. Saved or explicitly imported first edition, editable original sources and up to eight additional sources. No automatic startup fetch. |
| WID-125–140 | Conditional | `widgets/feed.rs`, `widgets/paper/web/read.rs`, `platform/public_web.rs`, `platform/public_web/https.rs`. RSS, Atom, metadata, image validation, destination checks and fallback. A feed can supply no suitable artwork. Publisher and codec behaviour remain open. |
| WID-141–147 | Conditional | `widgets/paper/web.rs`, `widgets/paper.rs`, `widgets/calendar.rs`. Combined updates, timestamps, cancellation, partial results and stale replies require authorised live sources. |

## Motion and appearance

| IDs | Coverage | Source and outstanding comparisons |
| --- | --- | --- |
| UI-001–010 | Source | `ui/view.rs`, `ui/style.rs`, `platform/drawing.rs`, `platform/composition/frame.rs`. Tabular figures, spacing, ink, glass, zero opacity, gradient rims, inset radius, two shadows and article contrast. Font, blur and lighting require rendered comparisons. |
| UI-011–023 | Source | `ui/motion.rs`, `ui/transitions.rs`, `platform/composition/transitions.rs`. Springs, interrupted waves, pointer origin, reduced motion and replay. |
| UI-024–033 | Source | `ui/view.rs`, `ui/transitions.rs`, `platform/composition.rs`. Press, release, ripple, selected colour, theme ink, toggle and keyboard feedback. |
| UI-034–043 | Source | `bar/mod.rs`, `drag.rs`, `desktop/samples.rs`, `platform/composition/transitions.rs`. Hop, lens, neighbouring icons, drag thresholds, sample movement and ghost identities. |
| UI-044 | Conditional | `drag.rs`, `platform/composition.rs`, `platform/thumbnails/rotation.rs`. Temporary previews rotate. An opt-in Windows capture session supplies the dragged window on compatible GPUs. Ordinary DWM thumbnails stay upright until a usable frame arrives and on fallback. |
| UI-045–060 | Source | `platform/composition.rs`, `platform/composition/frame.rs`, `panels/mod.rs`, `bar/mod.rs`. Reflow, owner visibility, morph, page reveal, retreat, context menu and reversal. |
| UI-061–067 | Conditional | `panels/switcher.rs`, `platform/thumbnails.rs`, `platform/composition/frame.rs`, `platform/composition/transitions.rs`. Hover deadlines, selection, press, visible crops and live DWM geometry. Immediate switcher content, independent 84 ms zoom and prompt thumbnail release follow the later user request. A colour brush dims the window. Desktop regions exclude unrelated applications. |
| UI-068–080 | Source | `bar/mod.rs`, `platform/composition.rs`, `platform/composition/transitions.rs`. Metadata revisions, marquee, volume flyout, screenshot flight, repeated notices and cleanup. |
| UI-081–089 | Source | `widgets/mod.rs`, `widgets/dock.rs`, `widgets/paper/render.rs`, `platform/composition/transitions.rs`. Edit mode, lens, drop, reader and news transitions. |

## Reference data and requested additions

| IDs | Coverage | Source and outstanding comparisons |
| --- | --- | --- |
| REF-001–004 | Source | `settings/storage.rs`, `input/fields.rs`, `widgets/mod.rs`, `panels/mixer.rs`. Independent stores for launchers, tasks, agenda, preview mixer levels, app identity and feeds. Check all edit and slider targets. |
| REF-005 | Example | `settings/schema.rs` and the source register document the distinction between active settings and unused HTML defaults. No invented controls. |
| REF-006–007 | Conditional | `ui/view.rs`, `platform/drawing.rs`, `desktop.rs`. Fluent and MDL2 glyphs, Windows and four-dot Start marks, app art, local overrides, logo inversion and fallbacks. Verify installed app identity, font coverage and individual symbols visually. |
| ADD-001–007 | Conditional | `panels/mixer.rs`, `platform/sources/audio/mixer.rs`, `platform/sources/media.rs`. Real volume and mute are scoped to validated sessions on the active output. Test reused IDs, changed devices and command cancellation. |
| ADD-008–014 | Conditional | `panels/player.rs`, `platform/spotify.rs`, `platform/spotify/oauth.rs`, `platform/sources/media.rs`. Player selection, playlist links and optional read-only library. Account access requires an explicit connection, public client ID and registered loopback. Live authorisation was outside this historical check. |
| ADD-015–019 | Conditional | `hardware.rs`, `platform/hardware.rs`, `platform/hardware/sensors.rs`. Bounded graphs and adapter matching. Missing or ambiguous temperatures stay unavailable. |
| ADD-020–024 | Conditional | `gaming.rs`, `platform/gaming.rs`, `desktop.rs`. Fullscreen detection, process lifetime and selected-module visibility. Test simultaneous processes, protected windows and late samples. |

## Historical release boundary

The default was a window beside Explorer. A process-scoped Alt+Tab hook routes switching. The optional overlay uses work areas and a registered return chord. The packaging directory contains source for build, signing, verification, backup, restore-point creation, install, rollback and removal. At this checkpoint no package had been signed or deployed. Test shortcuts and cancellation, cold launch, geometry, game suppression and recovery independently. No running memory, security, frame-rate or visual-parity verdict follows from compilation.
