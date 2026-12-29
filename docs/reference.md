# Reference register

These names and line references identify the archived HTML preview. The archive is separate from the repository. Preserve the comparison IDs and record any approved differences. For later decisions, see the [acceptance notes](acceptance.md) and [desktop controls](../crates/app/README.md).

## Baseline

Static comparison checked each JavaScript and CSS file against the archived sources and the HTML. The page template was compared around its generated fields and the feed definitions were compared as embedded JSON. Neither asset file is part of the native build.

| Local reference | SHA-256 |
| --- | --- |
| `Glassbar.html` | `d5d3f06084b22cfb3cce1544b46007a56a0a56bd3d79ee1881b7233c4afd873e` |
| `Glassbar-source.zip` | `26b91626e1d50e4446fa7c0baf0050fcb12b4e000bbabecfea52e7e344962587` |

Use the archived `Glassbar/src` folder for these line references. The archive and the personalised browser file stay separate from native distribution. The `Glassbar` name identifies the earlier preview.

| Source | Lines | Native comparison |
| --- | ---: | --- |
| `base.js` | 148 | F01–F03 defaults, theme, icons and state |
| `dock.js` | 186 | F04, F07, F09, F12 bar and priorities |
| `events.js` | 197 | F01–F18 commands and updates |
| `extras.js` | 87 | F07, F10, F11 meters, controls and annotation |
| `feeds.json` | 9 | F18 default feed slots |
| `glass.css` | 192 | F01–F06 layout, controls, typography and effects |
| `input.js` | 227 | F01–F18 input, focus and gestures |
| `motion.js` | 139 | M01–M08 curves and feedback |
| `news.css` | 49 | F17 editorial layout and motion |
| `page.html` | 42 | F01 surface order and input types |
| `panels.js` | 201 | F01, F05, F08 panel behaviour and contents |
| `paper.js` | 128 | F17 news, stories and market views |
| `player.css` | 27 | F09 player layout and transitions |
| `player.js` | 62 | F09 player, speaker and hover flyout |
| `reader.js` | 135 | F18 sources and image handling |
| `settings.js` | 88 | F01–F03 settings and per-feature preferences |
| `surfaces.css` | 120 | F04–F12 responsive panels and windows |
| `widgets.css` | 86 | F13–F16 widget layout and motion |
| `widgets.js` | 187 | F13–F17 editor and widget settings |
| `windows.js` | 127 | F04–F06 launcher, switcher, menus and guide |

## Action index

These 109 names are every branch of `command` in `events.js`. Numbers refer to source lines. A command can serve multiple surfaces. Its primary feature case is listed here. Controls with no dispatch branch, including text and range fields, are covered separately in the detailed checklists.

| Feature | Dispatcher names and lines |
| --- | --- |
| F01 | `close` 69, `guide` 70, `hideTools` 119, `fullscreen` 120, `quit` 121, `resume` 123 |
| F02 | `settings` 71, `set` 97, `resetOpacity` 98, `toggle` 99, `preset` 117, `reset` 118, `customWall` 159, `setWall` 127 |
| F03 | `clearRecent` 146, `clearWindows` 147, `clearClips` 148 |
| F04 | `app` 83, `pin` 87, `pinStart` 87, `hideApp` 88, `restoreApps` 89, `icon` 159, `original` 160, `island` 109, `reveal` 124 |
| F05 | `start` 70, `clear` 125, `calc` 126, `power` 81, `demo` 82 |
| F06 | `switch` 70, `switchTo` 83, `closeApp` 90, `max` 91, `min` 92, `moveScreen` 93, `tile` 94 |
| F07 | `widget` 70, `game` 114, `stopGame` 116 |
| F08 | `home` 70, `tab` 128, `setTimer` 129, `pauseTimer` 134, `stopTimer` 135, `month` 136, `today` 137, `day` 138, `focus` 139, `addEvent` 140, `deleteEvent` 141, `addTodo` 142, `done` 143, `removeTodo` 144 |
| F09 | `volumePop` 72, `playerMute` 73, `music` 161, `loadAudio` 167, `song` 168 |
| F10 | `quick` 70, `trayApp` 95, `tray` 96, `st` 104, `choose` 108, `colour` 111 |
| F11 | `clips` 70, `sort` 149, `clip` 150, `newClip` 151, `keepClip` 152, `removeClip` 153, `sampleShot` 154, `editClip` 155, `ink` 156, `clearSketch` 157, `saveSketch` 158, `importPicture` 159 |
| F12 | `pill` 77, `notification` 110, `dismiss` 145 |
| F13 | `editDesktop` 169, `custom` 170, `removeWidget` 171, `restoreWidget` 172, `layoutDefault` 173, `inheritShadow` 174, `resetWidget` 175, `wt` 176, `ws` 177 |
| F15 | `pickDay` 178, `calMove` 179, `calToday` 180, `eventDay` 181 |
| F16 | `launchQuick` 83, `chooseApp` 182, `chooseTab` 183, `addFast` 184, `browseExe` 185 |
| F17 | `news` 186, `score` 191, `results` 192, `prices` 192, `read` 193, `nextStory` 194 |
| F18 | `refreshNews` 187, `feeds` 188, `applyFeed` 189, `restoreFeed` 190 |
| F14 | Clock choices use F13 shared widget actions. Time updates use the visibility-aware clock tick. |

## State and field inventory

The following groups include all 84 base default keys. Their values and conditions belong to the feature checklists. Personal strings and pin lists are intentionally omitted.

- `order`, `pins`, `startPins`, `tray`, `name`, `scale`, `clock`, `monday`, `position`, `align`
- `hide`, `size`, `equal`, `pillHeight`, `pillWidth`, `padding`, `spacing`, `iconSize`, `slot`, `radius`
- `edge`, `shadow`, `blur`, `tint`, `unifiedOpacity`, `sharedOpacity`, `pillOpacity`, `startIcon`, `theme`, `accent`
- `background`, `style`, `speed`, `magnify`, `zoom`, `labels`, `floating`, `middle`, `uniform`, `units`
- `disk`, `wallpaper`, `spotify`, `playerVolume`, `media`, `timer`, `stash`, `tasks`, `notifications`, `calendar`
- `focus`, `recent`, `allApps`, `files`, `inPill`, `quiet`, `seconds`, `codes`, `screenMode`, `both`
- `reserve`, `game`, `showTools`, `animate`, `scrollTitle`, `album`, `startKey`, `quickKey`, `altKey`, `clipsKey`
- `aiNumber`, `aiDetail`, `themeCity`, `temp`, `updates`, `widgets`, `recentApps`, `todo`, `agenda`, `trayVolume`
- `sticky`, `extraPins`, `hidden`, `role`

- [ ] `REF-001` Check `pins` and `startPins` independently. Persist `todo`, `agenda` and `trayVolume` separately from the current selection. Preserve `usage`, `customApps`, `desktops` and `feeds` added during initialisation.
- [ ] `REF-002` Check text and colour edits for `cfg:name`, `cfg:themeCity`, `accent`, `wc:accent`, `wc:ink`, `newsHeader`, `region`, `feedLabel` and `feedURL`.
- [ ] `REF-003` Compare `find`, `chooser`, `clipSearch`, `todo`, `event`, `newClip` and `duration` including clear, Enter, selection, scrolling and cancelled inputs.
- [ ] `REF-004` Check `setRange` dispatch for main settings, individual `opacity:` values, `wd:` widget fields, `mix:` channels, `playerVolume`, `seek`, `volume` and `bright`. Confirm min, max, unit, step, readout and target.
- [ ] `REF-005` Account for dormant defaults `codes`, `sticky` and `extraPins`. No corresponding active HTML control was found. Keep them documented without inventing settings.

## Motion index

JavaScript calls with a named motion key are listed by file and line. Shared helpers can animate several surfaces. CSS rows include transition overrides and reduced-motion rules as well as keyframes. The [motion checklist](../crates/ui/README.md) describes each effect.

| Case | Call site | Motion key |
| --- | --- | --- |
| M01 | `motion.js` 112 | `wave` |
| M01 | `motion.js` 119 | `rising` |
| M02 | `motion.js` 61 | `lift` |
| M02 | `motion.js` 67 | `press` |
| M02 | `motion.js` 76 | `ripple` |
| M03 | `motion.js` 82 | `hop` |
| M03 | `motion.js` 85 | `hop` |
| M03 | `windows.js` 46 | `appear` |
| M04 | `input.js` 77 | `drop` |
| M04 | `motion.js` 130 | `shift` |
| M05 | `motion.js` 41 | `appear` |
| M05 | `motion.js` 45 | `exit` |
| M05 | `motion.js` 50 | `morph` |
| M05 | `panels.js` 57 | `content` |
| M05 | `panels.js` 112 | `rotate` |
| M05 | `panels.js` 128 | `rotate` |
| M05 | `panels.js` 134 | `out` |
| M06 | `windows.js` 82 | `selection` |
| M07 | `dock.js` 36 | `mediaWidth` |
| M07 | `dock.js` 38 | `content` |
| M07 | `motion.js` 137 | `flight` |

| Case | CSS location | Selector or rule |
| --- | --- | --- |
| M02 | `glass.css` 9 | `button,a` |
| M05 | `glass.css` 55 | `#wall` |
| M06 | `glass.css` 56 | `#shade` |
| M01 | `glass.css` 71 | `.isle` |
| M03 | `glass.css` 96 | `.launch .lens,.launch .mark` |
| M07 | `glass.css` 117 | `.playing em` |
| M07 | `glass.css` 118 | `@keyframes pulse` |
| M04 | `glass.css` 137 | `.ghost` |
| M02 | `glass.css` 148 | `.appTile img` |
| M02 | `glass.css` 173 | `.toggle i` |
| M08 | `news.css` 8 | `.paperScroll button` |
| M08 | `news.css` 12 | `.articleImage` |
| M07 | `player.css` 2 | `.companion` |
| M07 | `player.css` 24 | `.marquee` |
| M07 | `player.css` 25 | `@keyframes crawl` |
| M06 | `surfaces.css` 93 | `.winTile` |
| M02 | `surfaces.css` 102 | `.still *,.still *:before,.still *:after` |
| M08 | `widgets.css` 14 | `.editing .widgetBody` |
| M08 | `widgets.css` 15 | `.editing .widget:nth-child(even) .widgetBody` |
| M08 | `widgets.css` 17 | `.dragging .widgetBody` |
| M08 | `widgets.css` 18 | `@keyframes jiggle` |
| M08 | `widgets.css` 61 | `.fast>*` |
| M08 | `widgets.css` 65 | `.quickDock.noMotion *` |

## Icon comparison

- [ ] `REF-006` Verify each named symbol against the preview at the same size, colour, weight and scale. The reference uses Segoe Fluent Icons with Segoe MDL2 Assets fallback. Glyphs that share a code point may still represent different actions.
- [ ] `REF-007` Compare the independent Windows and four-dot Start marks. Verify installed app artwork, document icons, cover art, fallback glyphs and local overrides separately. Do not embed personal app lists or screenshots.

| Symbol | Code | Symbol | Code | Symbol | Code |
| --- | --- | --- | --- | --- | --- |
| `search` | U+E721 | `x` | U+E711 | `plus` | U+E710 |
| `minus` | U+E738 | `settings` | U+E713 | `home` | U+E80F |
| `pin` | U+E718 | `unpin` | U+E77A | `power` | U+E7E8 |
| `left` | U+E76B | `right` | U+E76C | `down` | U+E70D |
| `up` | U+E70E | `back` | U+E72B | `check` | U+E73E |
| `star` | U+E734 | `sun` | U+E706 | `moon` | U+E708 |
| `wifi` | U+E701 | `bt` | U+E702 | `volume` | U+E767 |
| `muted` | U+E74F | `monitor` | U+E7F4 | `sound` | U+E7F5 |
| `mic` | U+E720 | `shield` | U+EA18 | `more` | U+E712 |
| `exit` | U+E7E8 | `add` | U+E710 | `lock` | U+E72E |
| `edit` | U+E70F | `redo` | U+E72C | `reload` | U+E72C |
| `info` | U+E946 | `erase` | U+E74D | `clip` | U+E77F |
| `file` | U+E8A5 | `folder` | U+E8B7 | `cloud` | U+E753 |
| `screen` | U+E9A6 | `apps` | U+E8A9 | `globe` | U+E774 |
| `cpu` | U+EEA1 | `disk` | U+EDA2 | `memory` | U+EEA0 |
| `timer` | U+E916 | `clock` | U+E823 | `bell` | U+EA8F |
| `list` | U+EA37 | `keyboard` | U+E765 | `brush` | U+E790 |
| `bolt` | U+E945 | `music` | U+E8D6 | `next` | U+E893 |
| `prev` | U+E892 | `play` | U+E768 | `pause` | U+E769 |
| `heart` | U+EB51 | `copy` | U+E8C8 | `arrowUp` | U+E74A |
| `arrowDown` | U+E74B | `tiles` | U+ECA5 | `colour` | U+EF3C |
| `plane` | U+E709 | `focus` | U+E916 | `cast` | U+E7F2 |
| `record` | U+E7C8 | `shot` | U+E722 | `photo` | U+E91B |
| `switcher` | U+E7C4 | `full` | U+E740 | `restore` | U+E73F |
| `calendar` | U+E787 | `unplug` | U+E8CD | `calculator` | U+E8EF |
| `people` | U+E716 | `store` | U+E719 | `pen` | U+E70F |
| `eye` | U+E7B3 | `game` | U+E7FC | `time` | U+E823 |
| `pro` | U+E7BE | `mute` | U+E74F | `network` | U+E968 |
| `reset` | U+E777 | `zoom` | U+E71E | `weather` | U+E706 |
| `settingsAlt` | U+E9E9 | `close` | U+E8BB | `max` | U+E922 |
| `min` | U+E921 | `window` | U+E8A7 | `link` | U+E71B |
| `save` | U+E74E | `start` | U+E8A9 | `note` | U+E70B |
| `page` | U+E8FD |  |  |  |  |
