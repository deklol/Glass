# Glass UI · appearance and motion

Use the approved local `Glassbar.html` as the visual reference for the Rust port. Filenames refer to the separate preview's `work/src` directory. Keep the UI library independent of platform APIs, personal content and application state. Pass it measured bounds, appearance values, input and elapsed time.

These are **open native verification cases**. Check each item after comparing the rendered interaction at matching scale, theme and speed. Record exceptions and evidence in the test report. See [feature acceptance](../../docs/acceptance.md) and [performance checks](../../docs/performance.md). The source trace alone establishes no native result.

## Appearance

Reference points are `base.js` defaults, `setTheme`, `pillOpacity`, `widgetOpacity`, `paintBackground`, `dock.js` `fitBar`, `settings.js` `backgroundSettings`, `events.js` `resetStyle` and `setIndividualOpacity`. Compare the matching selectors in `glass.css`, `surfaces.css`, `widgets.css` and `news.css`. Dimensions below use logical pixels before scaling.

- [ ] `UI-001` Start bottom centre at 100% with Windows Start. Match 44 px equal heights, 24 px radius, 10 px horizontal padding, 8 px gaps and edge inset, 26 px icons and 42 px slots. The slot minimum is icon size plus 5. Original uses 40 px groups, 46 px media, four dots and 100% shadow.
- [ ] `UI-002` Match Memory, CPU, Disks and Network widths of 139, 140, 136 and 177 px at default padding. Allow 16 px total horizontal clearance. `fitBar` reduces scale, hides optional groups and constrains the scrolling launcher. Below 540 px under pressure, narrow mode fades its last 20 px.
- [ ] `UI-003` Match Segoe UI Variable Text with Segoe UI fallback, 13 px base at 1.36 line height, 12 px secondary text and tabular bar numerals. Use a 2 px inset focus outline and a bottom accent on focused search or text fields.
- [ ] `UI-004` Dark defaults to base `#161619`, ink `#fbfbfc`, secondary `#e0e1e3`, accent `#f4b489`. Light uses `#f9f8f5`, `#18181b`, `#45454c` and mixes 48% black into accent text. System follows theme changes. Widget Auto inherits, with independent Light, Dark, accent and text overrides.
- [ ] `UI-005` Default Live tint is 58%, blur 28 px and shadow strength 65%. Test tint 30–95%, blur 0–54 px and shadow 0–140%. Panels, tips and menus use at least 77% backing in Dark or 76% in Light.
- [ ] `UI-006` Resolve pill backing from shared override, then individual value, then theme. Live uses tint. Wallpaper uses rounded 45 + 0.55 × tint percent and disables bar backdrop filtering. Solid defaults to 100% and zero blur. Preserve explicit zeroes.
- [ ] `UI-007` Clock, Calendar, Quick access and News default to 62%, 66%, 58% and 76%. Clock Text only gives zero. Shared opacity overrides all pill and widget values without replacing them. Disable it to recover each saved choice.
- [ ] `UI-008` Apply opacity to the backing alone. With fractional opacity A, backdrop strength is the lesser of 1 and 3A. Multiply blur by strength and add 0.42 times strength to unit saturation. At zero remove glass, rim, filter and shadow. Keep controls and focus visible.
- [ ] `UI-009` Match the 1 px inset rim and two black shadows with vertical offset/blur pairs of 7/26 and 2/7 px. Multiply alphas 0.57 and 0.32 by shadow strength and by 0.55 in Light. Widget shadow overrides inherit again on reset.
- [ ] `UI-010` Keep news text readable even at zero glass. `paper.js` `setPaperContrast` backs the header, story buttons and footer in black or white. Additional alpha is the positive part of (0.77 − A) / (1.001 − A). Custom ink gets full backing, black above relative luminance 0.179 and white otherwise.

## Timing and interruption

See `motion.js` `motion`, `rate`, `millis`, `curve`, `animate` and `spring`. Durations below are milliseconds at Normal speed. Positive Y points down. Edgeward means down on the bottom bar and up on the top bar.

| Spring | Angular frequency (rad/s) | Damping ratio | Normal duration (ms, rounded) |
| --- | ---: | ---: | ---: |
| panel | 15 | 0.78 | 650 |
| retreat | 19 | 1 | 400 |
| follow | 22 | 0.82 | 421 |
| sink | 24 | 1 | 317 |
| bounce | 25 | 0.42 | 724 |
| swing | 13 | 0.50 | 1169 |
| feedback | 32 | 1 | 238 |

- [ ] `UI-011` Match the damped unit step from rest. Duration in milliseconds is 7600 / (frequency × damping ratio). The preview linearly interpolates 55 evenly spaced samples including both ends and fixes the last at 1. Preserve intended overshoot.
- [ ] `UI-012` Divide scripted durations and animation delays by 0.72 for Relaxed, 1 for Normal or 1.4 for Snappy. CSS `--smooth` is 150 divided by speed. `--ease` is cubic Bézier (0.16, 0.8, 0.2, 1). CSS transitions without an explicit curve use CSS ease. Fixed CSS times and interaction deadlines keep wall time.
- [ ] `UI-013` Springy is the default. Calm sets damping to 1 even for distance-dependent springs and suppresses launcher hops, dips and screenshot flight. Other transitions, magnification and widget editing remain available.
- [ ] `UI-014` Animations off or system reduced motion skips new scripted motion. `surfaces.css` `.still` disables transitions and keyframes including pseudo-elements. `input.js` resets both magnifiers on preference change. Verify immediate usable final states, focus, dismissal and timers even when changing preference mid-effect.
- [ ] `UI-015` Replace only the same element's same motion key, hold the starting frame during delay and leave the committed destination on completion. Preserve independent transform components. Reverse from visible values and discard stale completion callbacks. Check rapid reversal separately because the preview explicitly samples current values only on some paths.

## M01 · Reveal and hide

`motion.js` `wave`, `dock.js` `hideState` and `scheduleHide`, `input.js` edge and bar handlers, `events.js` `command`, `glass.css` `#edge`, `.isle` and `#bar.asleep`.

- [ ] `UI-016` Reveal on startup from screen centre or on contact with the 6 px edge from pointer X. Ignore repeats. Suppress edge reveal during game mode and restore on exit.
- [ ] `UI-017` For each visible group measure horizontal distance d to its nearest edge, zero inside. Proximity p falls linearly from 1 to 0 across 600 px. Start 76 px edgeward and shift 24% of the horizontal distance from group centre toward the pointer, capped at ±150 px.
- [ ] `UI-018` Animate group scale from 0.66 − 0.36p to 1 and opacity from 0 to 1 alongside translation. Use frequency 23 + 4p and damping 0.78 − 0.24p. Stagger by (d − nearest distance) / 8, capped at 120 ms. Clamp opacity and keep scale at least 0.1.
- [ ] `UI-019` The `rising` animation raises each launcher separately from 20 px edgeward using the same spring rule with distance to icon centre and a 400 px falloff. Add 0.275 ms per pixel to its group delay, capped at 120 ms extra.
- [ ] `UI-020` Hide with sink, 76 px edgeward travel, 60% of the horizontal offset, scale 0.72 and opacity zero. Stagger outside in by (farthest distance − d) / 20, capped at 120 ms. Disable hidden hit targets.
- [ ] `UI-021` Match the separate `.isle` opacity transition over `--smooth` for visibility changes, including panel ownership and drag dimming.
- [ ] `UI-022` For **Always** or a maximised window under **When in the way**, wait 700 ms and recheck panel, menu, hover and drag. Cancel on re-entry. Keep the bar visible under **Never**.
- [ ] `UI-023` Replay hides the bar and starts revealing it again after 350 speed-adjusted ms.

## M02 · Feedback

`motion.js` `lift`, `press`, `bloom`, `input.js` pointer handlers and `haltPress`, `glass.css` control selectors, `base.js` `setTheme`.

- [ ] `UI-024` Lift a hovered non-launcher group 3 px away from the edge with follow. Return on leave from the current translation.
- [ ] `UI-025` Press a group to 0.955 scale or launcher button to 0.8 with feedback. Exclude media transport and the volume companion.
- [ ] `UI-026` Release to 1 with bounce from the current scale on pointer up, cancellation, drag start or loss of focus.
- [ ] `UI-027` For eligible window, panel, toolbar and menu buttons, grow the `.flood` ripple around the pointer from 0 to 130% radius while fading from 0.24 to zero over 420 ms ease-out. Remove it on completion.
- [ ] `UI-028` Transition `button` and `a` background colour over `--smooth` for hover and active choices.
- [ ] `UI-029` Transition the same controls' foreground colour over `--smooth`.
- [ ] `UI-030` Transition control scale over `--smooth` with `--ease`. Ordinary pressed buttons outside pills and widgets reach 0.968.
- [ ] `UI-031` Slide `.toggle i` 17 px horizontally on activation and back on deactivation over `--smooth`.
- [ ] `UI-032` Move `.appTile img` up 3 px on hover and back over `--smooth` with `--ease`.
- [ ] `UI-033` Transition `#wall` brightness and night tint over a fixed 200 ms. Brightness 84 gives unit gain. Night light adds 0.42 sepia.

## M03 · Launch and magnification

`motion.js` `hop` and `lens`, `windows.js` `showApp`, `minimise` and `closeApp`, `glass.css` `.launch`, `.lens` and `.mark`.

- [ ] `UI-034` New launch hops 15 px away from the edge over 520 ms about bottom centre. Match the six poses below.
- [ ] `UI-035` Activating an existing app uses the same poses at 6 px over 520 × √(6/15) ms, approximately 329 ms.
- [ ] `UI-036` Minimising starts 7 px edgeward and returns with bounce. Calm skips all three icon effects.
- [ ] `UI-037` Match the simulated window `appear` animation from the launcher's upper-left toward the destination centre using panel. Scale 0.2 to 1 and reach full opacity at half spring progress. Keep simulated motion separate from actual Windows activation.
- [ ] `UI-038` Minimise hides after `vanish`. Reopening cancels pending exit. See M05 for timings.
- [ ] `UI-039` Close removes the simulated window after `vanish` and reflows the launcher list.
- [ ] `UI-040` Magnify each app about 50% × 65% over 110 ms divided by speed with `--ease`. Proximity p falls linearly to zero at 92 px times bar zoom from icon centre. Apply p²(3 − 2p) to the extra scale. Default peak 140%, adjustable 105–170%. Reset on leave. The first native trial failed the user’s motion comparison. For the revised native launcher compare shared pointer movement and the 140 ms strength transition on entry and exit against Smooth. The HTML uses a 110 ms transition on each target. Recheck fast reversals, edges, disabled animation and source clarity.
- [ ] `UI-041` Start hover independently scales its mark to 1.16 with the same origin and transition. Start rotation belongs to M05.

| Hop progress | 0% | 8% | 36% | 64% | 80% | 100% |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Height fraction | 0 | 0 | 1 | 0 | 0.16 | 0 |
| X scale | 1 | 1.08 | 0.95 | 1.10 | 0.99 | 1 |
| Y scale | 1 | 0.84 | 1.08 | 0.87 | 1.03 | 1 |

Segments starting at 8% and 64% use cubic Bézier (0.2, 0.75, 0.45, 1). The others use (0.55, 0, 0.8, 0.25).

## M04 · Drag and reflow

`input.js` `followDrag` and `endPointer`, `motion.js` `flipFrom`, `windows.js` `syncLaunchers`, `dock.js` `drawBar`, `glass.css` `.ghost`.

- [ ] `UI-042` Begin after 9 px for a group including Start, 5 for an app, 14 for a preview, 3 for a window or 6 for quick access. Cancel the hold, release press and hide the tip as applicable.
- [ ] `UI-043` Move windows directly with the pointer and keep the title reachable. For other drags, translate a 95% opaque ghost without lag and dim the source to 24%.
- [ ] `UI-044` Tilt a dragged preview by 0.4° per pixel of horizontal pointer movement, clamped to ±10°. Transition rotation over a fixed 180 ms with `--ease`. Ordinary DWM thumbnails stay upright. With **Rotate live window previews** enabled, verify the live image and frame tilt together on supported hardware. Compare unavailable, protected and reduced-motion cases separately.
- [ ] `UI-045` Reorder at sibling centres. The `shift` animation moves displaced groups and launcher pins from their previous rectangles with follow, dividing screen displacement by bar zoom. Ignore changes under 0.5 px on both axes. Quick access siblings reorder immediately.
- [ ] `UI-046` Repeat the same reflow for changed launcher membership, reordered groups, media width and panel space changes. Keep identity stable across redraws.
- [ ] `UI-047` On non-window drop, spring from 0.92 to 1 with swing. Preview drop activates and positions the window. Remove the ghost, restore opacity, clear magnification and suppress clicks for 120 ms.
- [ ] `UI-048` Check interruption. The preview routes pointer cancellation through release. Focus loss clears the drag and ghost separately. Verify no stranded grab, dimmed item or stale click.

## M05 · Panels, menus and tips

`panels.js` `openPanel`, `refresh`, `positionPanel`, `setSpace`, `resetSpace` and `closePanel`. Shared effects are `motion.js` `morph`, `pop` and `vanish`.

- [ ] `UI-049` Expand an attached surface with the panel spring, interpolating position, size and configured pill radius to 24 px. Keep dimensions at least 1 px. Switch from the visible panel rectangle when already open.
- [ ] `UI-050` Anchor Home, Start and Stash to the media group, Quick Settings to the right edge of status, with launcher fallback. Mirror the vertical edge and clamp to an 8 px inset.
- [ ] `UI-051` Rotate the Start mark 0° to 90° with the panel spring.
- [ ] `UI-052` Hide the owner, displace neighbours outward with M04 reflow, preserving scaled gaps, and hide groups crossing the 3 px screen margin. Reverse on close. Floating panels leave groups in place.
- [ ] `UI-053` On attached width changes over 3 px, including search, retarget bounds with follow. Floating and centred panels skip this morph.
- [ ] `UI-054` Fresh page content fades in from 5 px below over 150 ms linear after 30 ms. Refreshes preserving state retain scroll, caret and focus without replaying entry.
- [ ] `UI-055` Pop centred and floating surfaces from opacity zero and scale 0.945 to full over 140 ms with cubic Bézier (0.2, 0.75, 0.2, 1). Floating panels leave 14 px to the anchor. Switcher uses M06.
- [ ] `UI-056` Vanish floating and centred surfaces over 112 ms linear from full opacity and scale to zero opacity and scale 0.95. Complete immediately with motion disabled.
- [ ] `UI-057` On attached close, fade page content out over 80 ms linear.
- [ ] `UI-058` Retreat bounds to the owner and restore the configured radius. The preview hides on completion or its 290 ms speed-adjusted fallback, earlier than the nominal 400 ms retreat.
- [ ] `UI-059` Rotate Start back 90° to 0° with retreat. Restore opener focus when requested, disable closing hits and invalidate stale close callbacks when reopened. Verify rapid open, close, reopen and panel replacement.
- [ ] `UI-060` `windows.js` `openMenu` uses normal pop, inward placement and 6 px margins. `hideMenu` hides immediately.
- [ ] `UI-061` `dock.js` `previewApp` and `showTip` pop a thumbnail or label after 450 ms, or 60 ms when switching visible app tips. Start waits 450 ms and general hints 550 ms. Suppress previews during drag or open panels.
- [ ] `UI-062` `dock.js` `clearHover` waits 260 ms before vanish. Entering the tip cancels the wait. `hideTip` dismisses immediately. Re-entry cancels stale exit.

## M06 · Window switcher

`windows.js` `switchPage`, `cycleSwitch` and `selectTile`, `input.js` keyboard handler, `panels.js` `positionPanel`, `surfaces.css` `.winTile`, `glass.css` `#shade` and `.selection`.

- [ ] `UI-063` The HTML baseline used an 84 ms pop and 112 ms vanish. The later instant-switching request overrides the delayed content fade and exit. Show full-opacity tiles from the first frame, animate the 84 ms zoom independently, remove thumbnails immediately on dismissal and skip zoom when motion is off. Select the second window when available or last on reverse entry.
- [ ] `UI-064` Transition the backdrop between transparent and `#06070a61` over `--smooth` on entry and exit. Verify desktop mode limits Glass to interactive regions so other applications stay clickable.
- [ ] `UI-065` Transition tile hover and selection background colour over `--smooth`.
- [ ] `UI-066` Transition pressed tile scale to 0.97 and back over `--smooth`.
- [ ] `UI-067` Scroll the chosen tile into view, then move a temporary 2 px accent ring from previous to selected bounds using follow. Use destination size and remove on completion. Verify rapid cycling, wrap, filtering, disappearing targets and empty results without stale rings.

## M07 · Media, notifications and screenshots

`dock.js` `mediaView`, `updatePill`, `notify` and `updateClock`, `base.js` `banner`, `player.js` `tuneMusic`, `fitBubble` and `dismissCompanions`, `extras.js` `screenshot`, `motion.js` `flight`.

- [ ] `UI-068` Resolve content in order of notification, screenshot, volume, timer, player and greeting. Skip identical content. Fade replacement content in from 4 px below over 150 ms linear.
- [ ] `UI-069` For visible width increases over 2 px with no panel open, expand `mediaWidth` with the panel spring and reflow neighbours. Keep equal heights stable. Artwork tint mixes 26% into the backing when enabled.
- [ ] `UI-070` Shrink `mediaWidth` with retreat under the same conditions and restore neighbouring positions.
- [ ] `UI-071` `glass.css` `.playing em` uses five alternating `pulse` loops with ease-in-out. Bar i from 0 to 4 takes 530 + 61i ms per leg, offset by −190i ms. At 0%, 47%, 73% and 100%, Y scales are 0.17, 0.49, 0.96 and 0.34 on a 17 px bar. Paused bars rest at 3 px.
- [ ] `UI-072` The HTML uses 9 s alternating legs. After the second trial the user requested slower adjustable scrolling. Check the native rate at 10, 24 and 60 logical pixels per second over the actual width overflow. Verify 1.2 s holds at each end of each leg, full visibility of the last characters, no movement for fitting titles, and no scrolling with reduced motion.
- [ ] `UI-073` `player.css` `.companion` fades opacity over a fixed 140 ms on speaker hover, focus or pin.
- [ ] `UI-074` Transition visibility over the same 140 ms. Preserve the 10 px pointer bridge to the vertical slider. Outside press unpins. Escape dismisses until re-entry.
- [ ] `UI-075` Scale the companion from 0.95 to 1 over a fixed 150 ms with `--ease`, pivoting at the bar-facing edge. Flip for top placement and maintain 7 px screen clearance.
- [ ] `UI-076` Player and media pill wheel input change only player volume by 3 percentage points. Status wheel input changes master volume by 2 and sets a 1500 ms display deadline checked on clock ticks. Keep the two targets separate.
- [ ] `UI-077` A new notification reveals the bar and replaces the previous expiry. Restore underlying content and schedule hide after 5 s by default, adjustable 2–15 s. Home clears the active toast.
- [ ] `UI-078` Quiet mode or disabled in-pill notices use the separate banner. Pop, replace its timer on repeat, then vanish after 3 s by default.
- [ ] `UI-079` Fly the screenshot from panel bounds or the fallback rectangle at 30% left, 22% top, 40% width and 45% height into the pill thumbnail. Interpolate position and size over 560 ms with cubic Bézier (0.22, 0.85, 0.22, 1). Remove on finish. Skip with Calm, reduced motion or missing endpoints.
- [ ] `UI-080` Screenshot feedback clears the toast and replaces the prior screenshot deadline. Restore content after notification duration plus a fixed 560 ms even when flight is skipped.

## M08 · Widget editing, quick dock and news

`widgets.js` `startHold`, `moveWidget`, `stopHold`, `widgetGeometry`, `setEdit` and `zoomDock`, `widgets.css`, `news.css`, `events.js` `command`.

- [ ] `UI-081` Hold 470 ms to edit. Cancel beyond 7 px of movement before activation. Existing edit mode grabs immediately. Suppress clicks for 350 ms on activation and 150 ms after release.
- [ ] `UI-082` `.editing .widgetBody` runs `jiggle` from −0.5° to +0.5° in fixed 240 ms ease-in-out alternating legs. Reverse the initial direction for even widgets. Keep edit controls stable.
- [ ] `UI-083` Stop jiggle on the dragged widget and change its outline to accent. Move or corner-resize directly with the pointer. Clamp within the viewport, save fractional position and measured size on release, then resume jiggle until editing ends.
- [ ] `UI-084` Quick access defaults to 37 px icons, 14 px gaps and 13 px padding. Apply M03 smoothstep over a 92 px radius with default peak 144%, adjustable 100–175%. Translate up by 5 px times linear proximity. Pivot at 50% × 58%.
- [ ] `UI-085` `.fast > *` transitions its combined translation and zoom over 120 ms divided by speed with `--ease`. Clear on leave and skip magnification while editing.
- [ ] `UI-086` Transition the independent pressed scale to 0.89 and back over `--smooth`. `.quickDock.noMotion` disables dock transitions and restores unit scale. Verify the Add control remains visible at narrow widths and overflow scrolls to centred items.
- [ ] `UI-087` `.paperScroll button` transitions the inset hover highlight over `--smooth`. This replaces the general button transition on story rows.
- [ ] `UI-088` `.articleImage` scales to 1.015 on story hover and back over a fixed 350 ms with `--ease`.
- [ ] `UI-089` News section changes reset story scroll, bring the selected tab into view and pop the story list over 140 ms. Next story uses the fresh page transition in M05.
