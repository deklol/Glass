# Desktop widget checklist

## Current desktop controls

- **News → Sources → Lead** moves a section's newest story to the front of the paper. The sections keep their tab order. Choose **Unpin** to go back to the usual order. Hiding the lead section clears its pin. If the section has no stories yet, another available headline appears first. A pin on a local file lasts only for the current session.
- In edit mode the toolbar looks for a free position away from the moveable widgets' corner controls. In a grid, a text-only headline next to a photo uses the extra height for a larger, vertically centred title.

- **News → Sources** shows every original, RSS, Atom and local section. Choose **Hide** to remove its tab and stories from the paper and exclude the publisher from combined refreshes. **Show** restores the saved section. Open an individual section to replace its feed, rename it or restore the original. Imported local files still last only for the session.
- For a paper consisting entirely of your own feeds, hide the four originals, add your RSS or Atom sources, and switch off **Football results**, **Crypto prices** and **Refresh GOV.UK holidays** in News settings. The calendar can continue marking offline holidays. A hidden calendar or disabled holiday markers also omit the GOV.UK request.
- **Premier League** accepts an ESPN football club page or numeric ID. Glass stores only the validated number. **Currency** chooses GBP, USD, EUR, CAD or AUD for the five public market quotes. Refresh to fetch a changed club or currency. A failed request keeps the previous edition without displaying old values under a new selection.
- **Refresh public data** shows the selected publishers, optional services and photo or relay permissions before a request. If no online sources remain, use **Manage sources** to choose one. Changing service selection during a combined refresh can cancel it to avoid publishing stale results.
- In month view use the wheel for previous or next month, then select the heading to return to today. On a narrow stacked layout, use the calendar heading to change months and the grid to scroll the desktop. Agenda view scrolls marked days first.

The comparison cases below preserve the original preview criteria. The controls above describe the local native revision and still need live desktop checks.

This checklist expands W05, [F13–F18](acceptance.md) and motion case M08. Each box is an open native acceptance check derived from the archived HTML preview. Record evidence and discrepancies alongside the applicable ID before ticking it. Browser file handling, saved examples and optional requests describe the reference only. Use synthetic fixtures for offline tests.

## F13 · Desktop and editor

Trace `widgets.js` through `placements`, `widgetGeometry`, `drawWidgets`, `startHold`, `moveWidget`, `stopHold` and `widgetSettings`. Check `widgets.css`, `dock.js`, `input.js` and `events.js` for controls and gestures.

### Placement

- [ ] `WID-001` Start with all four `cfg.desktops` entries visible. Map `clock` to Time and date, `calendar` to Calendar, `quick` to Quick access and `paper` to News. Default `off` is unset.
- [ ] `WID-002` Use logical pixels. For viewport width W and height H, clamp each side margin to 20–110 at 4.5% W and top to 64–154 at 8.2% H.
- [ ] `WID-003` Place the clock at the left and top margins. Width is 24.7% W bounded to 302–388. Height is 18.5% H bounded to 118–188.
- [ ] `WID-004` Align News to the right margin at the same top. Width is 39.6% W bounded to 450–630. Height is H minus top minus 90, bounded to 380–820.
- [ ] `WID-005` Place Quick access at 420 × 76 with top H minus 170. Centre it horizontally, limiting its left edge to the news left edge minus 438, with a floor of 12.
- [ ] `WID-006` Align Calendar 16 below the clock at the same width. Start with H minus clock height minus 198.
- [ ] `WID-007` When the initial dock left falls within 14 of the clock’s right edge or farther left, use dock top minus clock top minus clock height minus 35 for Calendar. Clamp to 198–368 before minimum sizing.
- [ ] `WID-008` Enforce minimum sizes of 200 × 90 for clock, 240 × 200 for calendar, 165 × 46 for dock and 300 × 250 for news.
- [ ] `WID-009` Cap width at W minus 18 and height at H minus 44 where minimums allow. Keep an 8 px edge margin where possible.
- [ ] `WID-010` Save final `x` and `y` as viewport fractions and `w` and `h` as logical sizes. Recalculate on viewport change and restore after restart.
- [ ] `WID-011` At widths up to 960, stack centred widgets with the dock first, 17 px gaps, 96% maximum width, vertical scrolling and touch panning. Keep editing controls reachable.
- [ ] `WID-012` In that stack, use the smaller of 700 px and 82% H for News with a 410 px minimum. Return to stored positions on a wider display.

### Enter, change and leave

- [ ] `WID-013` Open Edit desktop widgets from preview controls. F1 restores hidden preview controls. Edit desktop from widget settings closes the panel and enters editing.
- [ ] `WID-014` Hold the primary pointer for 470 ms on a widget. Exclude links, inputs and edit buttons except the resize handle.
- [ ] `WID-015` Cancel a pending hold on movement beyond 7 px, release, pointer cancellation or focus loss. Check the dock’s earlier reorder threshold separately.
- [ ] `WID-016` Hide tips, context menu and regular preview tools on entry. Block normal widget pointer actions and hover zoom during edits.
- [ ] `WID-017` Outline each body in translucent white at 2 px. Jiggle from −0.5° to +0.5° in 240 ms with alternating ease-in-out, reversing even siblings.
- [ ] `WID-018` Show 30 px circular controls inset outward 8 px. Place minus upper left, gear upper right and diagonal resize lower right. Check names and accent hover feedback.
- [ ] `WID-019` Grab immediately in edit mode. Move from the initial pointer offset or resize both dimensions from the lower right. Reapply bounds live.
- [ ] `WID-020` Raise the grabbed widget, stop its jiggle, switch grab to grabbing and use the shell accent outline. Restore editing feedback after release.
- [ ] `WID-021` Suppress accidental clicks for 350 ms on grab and 150 ms on release. End and save an active grab on release, pointer cancellation or focus loss.
- [ ] `WID-022` Open the matching settings from gear or right click anywhere on the widget. Leave editing and show the widget title, Close, scrollable Style and Appearance, instructions and footer actions.
- [ ] `WID-023` Use minus or Remove to set `off` and return to editing. Retain geometry, settings and pins. Test hiding the final visible widget.
- [ ] `WID-024` Show a labelled plus for each hidden widget in the scrolling edit toolbar. Restore one at a time without resetting its values.
- [ ] `WID-025` Choose Arrange to clear only `x`, `y`, `w` and `h` across visible and hidden widgets.
- [ ] `WID-026` Choose Reset in one widget to restore its entire defaults including geometry, shadow inheritance and any default pins. Preserve separate feed, event and usage records.
- [ ] `WID-027` Exit with Done, a pointer press outside both widgets and toolbar, or Escape after any higher-priority game, menu or panel closes.

### Shared controls and motion

Trace `base.js`, `settings.js`, `events.js`, `panels.js`, `motion.js`, `glass.css` and `surfaces.css`. Keys below belong to the selected widget unless prefixed with `cfg`. All sliders step by one and show their current unit. Check both endpoints, an intermediate value and reopening for each range. Exercise each choice and both states of each switch.

- [ ] `WID-028` Apply and save each change immediately. Preserve scroll, keyboard focus and text caret during in-place refreshes. Check unavailable storage and session-only state.
- [ ] `WID-029` Set Theme `theme` to Auto by default, Light or Dark independently. Auto follows shell theme including System changes.
- [ ] `WID-030` Check Background `opacity` from 0–100%. Defaults are clock 62%, calendar 66%, dock 58% and news 76%.
- [ ] `WID-031` In Backgrounds, check Use one opacity for all `cfg.unifiedOpacity` off by default and All pills and widgets `cfg.sharedOpacity` at 58%, adjustable from 0–100% when enabled.
- [ ] `WID-032` While overridden, disable individual Backgrounds controls and show Manage with the effective global percentage inside each widget. Preserve local values including Text only across restart.
- [ ] `WID-033` Disable the override to recover prior values. Restore default opacity affects only the selected widget. Changing or resetting the clock through Backgrounds clears Text only. Its local slider preserves that preference.
- [ ] `WID-034` At 0% remove fill, rim, backdrop blur, saturation and drop shadow. Preserve foreground opacity, hit areas, flyouts and the news reading layer.
- [ ] `WID-035` Above zero, scale blur and added saturation by three times the opacity fraction capped at one. Full added saturation is 42%. Use 26 px corners except on the dock. Solid sets shell blur to zero while retaining the chosen widget opacity.
- [ ] `WID-036` Set Drop shadow `shadow` independently from 0–140%. Unset follows `cfg.shadow`, initially 65%. Reset removes only the override. Disable slider and reset while effective background is zero.
- [ ] `WID-037` Compare shadow layers at vertical offsets 7 and 2 px, blur radii 26 and 7 px and base alpha 57% and 32%, scaled by strength and by 0.55 in Light.
- [ ] `WID-038` Adjust Font size `scale` from 65–135%, initially 100%, on clock, calendar and news. Dock uses icon controls.
- [ ] `WID-039` Pick Accent colour `accent` independently. Defaults are clock `#fcce95`, calendar `#ffbb85`, dock `#ffa66b` and news empty, inheriting `cfg.accent` initially `#f4b489`.
- [ ] `WID-040` Toggle Custom text colour `colour`, initially off. Reveal Text colour `ink`, initially `#ffffff`. Keep the chosen value when switching back to theme text.
- [ ] `WID-041` Verify Tab and Shift+Tab traversal including panel boundaries, visible focus, Enter and Space for buttons, Close and Escape, and focus return to a surviving opener.
- [ ] `WID-042` Show labelled hover tips after 550 ms while still over the control. Suppress during drag, editing or an open panel.
- [ ] `WID-043` Centre widget settings at nominal width 512, chooser 520 × 610, reader 580 and sources 620. Fit available room and interface scale with scrollable content.
- [ ] `WID-044` Fade panels in from 94.5% scale over 140 ms and out to 95% over 112 ms. Reveal fresh page content from 5 px below over 150 ms after 30 ms. Interrupt cleanly on rapid reopen.
- [ ] `WID-045` Compare Relaxed, Normal and Snappy rates of 0.72, 1 and 1.4 for speed-adjusted effects. Check Springy and critically damped Calm. Disable animation under reduced motion or global Animations off.
- [ ] `WID-046` On dock, news tabs and ticker, convert dominant vertical wheel movement into horizontal movement only with overflow. Preserve direct horizontal scrolling.

## F14 · Time and date

Trace `timeWidget` in `widgets.js`, `.timed` in `widgets.css` and clock updates in `input.js`.

- [ ] `WID-047` Choose Type `style` between Editorial by default, Digital in bold Consolas or monospace, and Classic in italic Georgia or serif.
- [ ] `WID-048` Set Time `format` to 24 h by default or 12 h independently of the bar clock. Centre tabular two-digit hours and minutes. Style the uppercase period marker smaller in accent colour.
- [ ] `WID-049` Toggle Show seconds `seconds`, initially off. When enabled add two digits and reduce time sizing from the smaller of 29% width and 54% height to 20% width and 52% height, before font scaling.
- [ ] `WID-050` Select Date `date` Long by default for full weekday, day and month. Check Short with abbreviated names, Numeric with British day/month/year, Weekday alone and Hidden.
- [ ] `WID-051` Remove the date and dot together when hidden. Darken the accent dot in Light. Centre the remaining time.
- [ ] `WID-052` Toggle Text only `textOnly`, initially off. Force local effective background to zero unless global opacity takes priority.
- [ ] `WID-053` Refresh visible time from the local clock each second. Skip hidden redraws. Verify midnight, time-zone changes and resume against current local time.

## F15 · Calendar

Trace `holiday` and `monthWidget` in `widgets.js`, `normalizeFeed` in `paper.js`, and Home in `panels.js`, `events.js` and `input.js`.

- [ ] `WID-054` Set Layout `style` to Month by default or Agenda. Start displayed `calMonth` and chosen `calChoice` on today.
- [ ] `WID-055` Move previous or next one month at a time across year boundaries, preserving the selected date. Activate the full month and year heading to reset both to today.
- [ ] `WID-056` Follow Week starts on Monday `cfg.monday`, initially on. Verify Monday-first and Sunday-first initials with seven columns and complete weeks, including leap February.
- [ ] `WID-057` Show adjacent-month dates at 80% opacity. Select them by actual date without changing the displayed month.
- [ ] `WID-058` Fill today in accent colour. Outline another selected day with a 1.5 px inset. Show a 4 px dot for events or holidays, darkened in Light and using foreground on today.
- [ ] `WID-059` Show a holiday name or full date on hover. Confirm keyboard activation selects the same day.
- [ ] `WID-060` Toggle Mark holidays `holidays`, initially on. Off suppresses regional and fixed holidays while retaining personal events.
- [ ] `WID-061` Populate Bank holidays `region` from the edition’s region keys, title-casing hyphenated names. Default to `england-and-wales`. Exercise each supplied region.
- [ ] `WID-062` Match the local year, month and day to that region first. Append “(substitute)” when source notes are present. Check available years before claiming coverage.
- [ ] `WID-063` When no regional match exists, check 1 January New Year’s Day, 14 February Valentine’s Day, 31 October Halloween and 5 November Bonfire Night.
- [ ] `WID-064` Also check 24 December Christmas Eve, 25 December Christmas Day, 26 December Boxing Day and 31 December New Year’s Eve.
- [ ] `WID-065` In Agenda show only marked days of the displayed month in chronological order. Prefer the holiday title, otherwise join events with middle dots. Support scrolling, selection and “No marked days this month”.
- [ ] `WID-066` Show selected day and abbreviated month below both views. Join holiday and all events with middle dots, truncate overflow and offer Add an event when empty.
- [ ] `WID-067` Activate the date note to enable Home Calendar, set its month and day to the selection and focus the event field.
- [ ] `WID-068` Add trimmed nonempty text up to 140 characters with Enter or plus. Save under the local date in `cfg.agenda`. Remove an individual event and check both views after restart.

## F16 · Quick access

Trace `quickWidget`, `zoomDock` and `chooseApp` in `widgets.js`, plus `widgets.css`, `input.js`, `events.js` and `panels.js`.

### Dock

- [ ] `WID-069` Set Shape `style` to Pill by default, Rounded or Square with respective radii of 80, 18 and 4 px.
- [ ] `WID-070` Adjust Icon size `size` from 18–66 px, default 37. Cap each button dimension at 85% of dock height.
- [ ] `WID-071` Adjust Icon spacing `space` from 2–38 px, default 14, and horizontal Padding `pad` from 0–28 px per side, default 13.
- [ ] `WID-072` Below 385 px width cap icons at 11.3%, spacing at 2.3% and side padding at 3% of the dock width.
- [ ] `WID-073` The HTML started `pins` with Firefox, File Explorer, Discord, Spotify, Steam and ChatGPT. On a fresh desktop use only uniquely resolved installed targets. Reopen a saved custom or intentionally empty dock and verify the saved choice survives.
- [ ] `WID-074` Honour session icon replacements and restoration. Check inversion of the default ChatGPT icon on light backgrounds without inverting custom artwork.
- [ ] `WID-075` Centre items when they fit, scroll horizontally with proximity snapping otherwise. Keep the round accent-hover plus last and reachable even with no pins.
- [ ] `WID-076` Toggle Animate icons `motion`, initially on. Adjust Hover zoom `zoom` from 100–175%, default 144%. Keep the setting when animation is disabled.
- [ ] `WID-077` For each pin reduce influence linearly from one at its horizontal centre to zero at 92 px. Smoothstep the zoom, lift by up to 5 px linearly and use a 50% × 58% origin.
- [ ] `WID-078` Check the speed-adjusted 120 ms transform and 89% pressed scale. At 100% zoom verify lift independently. Clear transforms on leave or reduced-motion change.
- [ ] `WID-079` Compare local motion off, global motion off and editing. Local motion governs icon effects separately from the shared reorder spring.
- [ ] `WID-080` Outside editing, drag a pin at 6 px travel before the hold fires. Cancel the hold, move a ghost and dim the original to 24%.
- [ ] `WID-081` Reorder across neighbour centres without animating siblings. Keep plus outside the reorder set. On release persist order, guard clicks for 120 ms and spring the dropped pin from 92%.
- [ ] `WID-082` Exercise cancellation and lost focus. Clear ghost, dimming and pending input without an unintended launch.
- [ ] `WID-083` Activate a pin to open the preview app or name-only notice. Count Glass opens in `cfg.usage`, including shared app and switch actions. Keep external activity out of ranking.

### App chooser

- [ ] `WID-084` Open Add to quick access via plus or Pinned apps → Edit apps. Focus the empty search field. Keep Close available.
- [ ] `WID-085` Start `chooserTab` on Most used. With no query rank by descending preview opens, breaking ties in favour of seeded taskbar pins.
- [ ] `WID-086` Switch to All apps. Deduplicate `cfg.customApps` first, then the locale-sorted union of icon labels and program names. Retain the selected tab during the session.
- [ ] `WID-087` Match case-insensitive substrings while typing, without usage sorting during search. Return to the first row on query change. Clear search with the conditional cross. Enter toggles the first visible result.
- [ ] `WID-088` Show an icon, label, positive open count and check or plus for each row. Toggle membership without closing the chooser. Test no matches with a Browse hint.
- [ ] `WID-089` Browse accepts `.exe` and `.lnk` case-insensitively. In the preview strip the extension, deduplicate the name in custom apps and pins, clear the picker and confirm name-only addition.
- [ ] `WID-090` Cancel or choose an unsupported file without changing pins. Preview selection never runs a program. Treat native target validation and missing-target handling as separate release checks.

## F17 · News, reader and data panels

Trace `paperWidget`, `storyCard`, `setPaperContrast`, `articlePage`, `priceLine`, `fixture` and `normalizeFeed` in `paper.js` against `news.css`, `widgets.css` and `events.js`.

### News surface

- [ ] `WID-091` Start with no masthead. Header `header` uses `newsHeader`, optional plain text up to 42 characters. Render a nonblank entry as one escaped line with ellipsis. Clearing or whitespace removes its space.
- [ ] `WID-092` Choose Layout `style` Feature by default with an enlarged lead and secondary rows, Grid with two equal columns, or List with secondary rows only.
- [ ] `WID-093` Toggle Story photos `images`, Crypto prices `markets` and Chelsea results `scores` independently, all initially on. Reclaim hidden rows. Keep navigation and actions in view.
- [ ] `WID-094` Open Manage sources from RSS feeds or Sources in the footer. Trigger Refresh data → Refresh or Refresh public feeds from the footer. News settings returns to the widget editor.
- [ ] `WID-095` Start `sectionName` at Front page, labelled All. Show the first story per section. Each section tab shows its own full list.
- [ ] `WID-096` Preserve initial order and attribution. UK uses BBC News, Chelsea uses Chelsea News, Wrestling uses WrestleZone and Technology uses BBC Technology. Append added sources after those slots.
- [ ] `WID-097` Keep the footer fixed while stories scroll vertically. Retain story scroll on ordinary redraws. On tab change reset to top, reveal the active tab and replay the 140 ms appearance transition.
- [ ] `WID-098` Render section and British short day/month byline above a wrapping headline. Suppress invalid dates. Use 2.48% of widget width bounded to 11–17 px before text scaling. Lead headlines use 1.53 times body size.
- [ ] `WID-099` Add a soft inset on story hover. Magnify the image to 101.5% over 350 ms. Use a 16∶9 cover crop, lead focal point 50% across and 10% down, and 14 px lead corners.
- [ ] `WID-100` Bound lead height using widget height minus 464 px, minimum 118 px and nominal maximum 29% of height. Secondary images use 23% width, height 10.25% bounded to 52–115 px. Grid uses full width at ratio 1.82.
- [ ] `WID-101` Below 450 px height compact footer gaps, scores, ticker and tabs with 11 px footer text. Below 385 px width tighten tab, fixture and action gaps and check square list thumbnails.
- [ ] `WID-102` Protect header, story cards and footer on glass. For opacity fraction A use the larger of zero and (0.77 − A) ÷ (1.001 − A) as backing alpha. Verify text at both extremes on light and dark wallpaper.
- [ ] `WID-103` With custom text use full protection. Choose black behind ink with linear sRGB relative luminance above 0.179 and white otherwise. Keep gain and loss colours legible in each tone.

### Story reader

- [ ] `WID-104` Open the selected story from All or its section. Show section heading, optional photo up to 42% viewport height with 16 px corners, publisher, local British date and time, wrapping headline and Close.
- [ ] `WID-105` Use Previous story and Next story within the source, wrapping both ways including a one-item source. Reset scroll and replay the content entrance.
- [ ] `WID-106` Show Read article only for a checked link. For originals require HTTPS, no credentials and an approved section publisher or BBC alternate host, including true subdomains. For custom articles use the public-address checks below.
- [ ] `WID-107` Require explicit activation to open an external destination. In the preview isolate the new tab from its opener and suppress referrer data. Verify Close and Escape leave the underlying section intact.

### Chelsea and markets

- [ ] `WID-108` Accept up to the first five completed matches. Require a nonempty set and two competitors per match. Preserve short team names, display scores, date and results link.
- [ ] `WID-109` Start `sportsIndex` at zero. Show FT, short date, home team, score pair and away team. Ellipsise long names. Older result increments and Newer result decrements with wraparound.
- [ ] `WID-110` Open Chelsea · Premier League from the fixture. Display the full scrollable set, row hover, ESPN attribution, last successful scores time or saved edition time and Close. Only open approved ESPN destinations.
- [ ] `WID-111` Require finite `gbp`, `gbp_24h_change` and `last_updated_at` for Bitcoin BTC, Ethereum ETH, Solana SOL, Ripple XRP and Dogecoin DOGE. Ignore extra symbols. Reject incomplete sets.
- [ ] `WID-112` Format GBP using British separators and zero to two decimals above £100, otherwise up to four. Show signed 24-hour change to two decimals. Zero gets a plus sign and gain colour.
- [ ] `WID-113` Check the single-line horizontal ticker, tabular figures, faded trailing edge and legible gains and losses. Open via click, Enter or Space.
- [ ] `WID-114` Verify Markets · GBP, five aligned rows, CoinGecko attribution link, Bitcoin update time from epoch seconds, Refresh public data and Close. Refresh uses the same combined operation as News.

## F18 · Sources, images and recovery

For the archived HTML trace `reader.js` from `feedSettings` through `applyFeed`, `loadSource`, `saveSource` and `restoreFeed`. Compare `edition.py` for initial offline examples and `refreshNews` in `paper.js` for explicit refreshes. A fresh desktop should show an empty edition until the user imports or refreshes one. Test reopening cached headlines and photos offline, including missing pictures and the 8,000,000-byte disk cap. Exercise failures with local fixtures. No publisher contact is required for this checklist review.

### Manage sources

- [ ] `WID-115` Start with the saved edition and `cfg.feeds` overrides. Preserve originals for restoration. Keep online image eligibility empty at startup. Show saved stories without making a request.
- [ ] `WID-116` List section, publisher and Original or RSS for each source. Open an existing section to replace or edit it, or choose Add RSS or Atom feed.
- [ ] `WID-117` Verify Back from the form returns to News sources. Back from that list opens News settings. Close dismisses the panel.
- [ ] `WID-118` Edit Section name `feedLabel`, optional and trimmed, maximum 25 characters. Prepopulate current labels. Fall back to feed title, then hostname, truncating the final label.
- [ ] `WID-119` Edit Public RSS or Atom address `feedURL`, trimmed and limited to 2,048 characters, with saved custom addresses prefilled. Warn against private or tokenised links and explain publisher and image host contact.
- [ ] `WID-120` Offer separate `relay` and `metadata` checkboxes, both initially off. Restore each saved choice when editing. Explain that relay shares the feed address with RSS2JSON and metadata reads article pages.
- [ ] `WID-121` Show the source-retention notice. On Load and save disable repeat submission and show “Checking stories and images…” as a status. Re-enable after errors and keep the current source intact.
- [ ] `WID-122` Ignore a late result after leaving the editor. On success preserve the replaced key or create a unique added key. Store `label`, `source`, `url`, `relay`, `metadata`, `items` and `at`.
- [ ] `WID-123` Close on success, select the new tab, scroll to top and show a four-second confirmation with count and publisher. Flag session-only storage if saving failed.
- [ ] `WID-124` Offer Restore original only for replaced built-ins and Remove feed for added sources. Clear the override, update time and online image eligibility. Return to All and reopen the list.

### Feed and image rules

- [ ] `WID-125` For `publicURL` resolve relative paths against the feed or article, decode escaped ampersands and limit input to 2,048 characters. Require HTTPS and a dotted hostname with alphabetic final label of at least two letters.
- [ ] `WID-126` Reject credentials, non-default ports, raw IPs, single-label hosts and local, lan, internal, localhost, home, test or invalid suffixes. Check the response destination as well. These string checks alone do not establish safe native routing.
- [ ] `WID-127` For `getPublicText` omit credentials and referrer, time out after 9 seconds and reject unsuccessful responses. Stop streaming above 3,000,000 bytes for a feed or 1,600,000 for an article page.
- [ ] `WID-128` Reject document type and entity declarations and malformed XML. Match namespace-independent element names. Inspect at most 12 candidates, RSS `item` nodes followed by Atom `entry` nodes.
- [ ] `WID-129` Prefer the first link with absent or alternate relation. Try its `href`, text and then GUID. Read dates in order from `pubDate`, `published`, `updated` or `date`.
- [ ] `WID-130` For `asText` strip tags, decode decimal references of one to six digits plus ampersand, double quote, right apostrophe and nonbreaking-space entities. Limit output to 210 characters. Keep publisher markup inert.
- [ ] `WID-131` Try direct XML first. Only with relay consent, fall back after a read or parse failure or empty candidate list. Read the relay title, article link and UTC publication time.
- [ ] `WID-132` Keep up to six stories with both title and usable address. Reject zero usable stories. Preserve readable undated custom entries.
- [ ] `WID-133` Search XML photos in order through content, thumbnail, enclosure, image, link and img. Require unspecified or image type or medium, and enclosure relation for links.
- [ ] `WID-134` Prefer `url`, `href` then `src` against the article. Skip MP3, MP4, M4A, WebM and OGG candidates. Then scan encoded content, content and description for an image.
- [ ] `WID-135` For relay images try thumbnail, enclosure thumbnail, image enclosure link, then embedded content and description.
- [ ] `WID-136` Examine image tag attributes up to 4,096 characters. Skip explicit numeric widths or heights below 48. Prefer `data-src`, `src` then the first `srcset` entry. Keep the first valid candidate.
- [ ] `WID-137` With metadata consent and photos enabled, inspect only stories still missing images. Accept `og:image`, `og:image:secure_url`, `twitter:image` and `twitter:image:src` via metadata property or name. Keep text if lookup fails.
- [ ] `WID-138` Distinguish initial edition photos from refresh. Initial examples allow JPEG, PNG, WebP and AVIF up to 480,000 bytes. Check thumbnail quality fallback and featured media in medium-large, medium and original order.
- [ ] `WID-139` Prefer embedded artwork. Only use checked remote photos for an explicitly loaded or refreshed source with photos enabled. Suppress referrer and dragging. Hide broken images while retaining text and actions.
- [ ] `WID-140` On reopening saved custom stories with uncached photo addresses, display “Saved · Refresh for photos” while photos are enabled and refresh is idle.

### Combined refresh

- [ ] `WID-141` Coalesce repeated requests with `fetching`. Display “Refreshing…” and combine original news, holidays, matches and prices with custom sources overriding the corresponding slots. Hiding display rows does not prune the preview request set.
- [ ] `WID-142` Handle each source independently. For original JSON requests omit credentials and referrer, allow 12 seconds and reject unsuccessful responses.
- [ ] `WID-143` Inspect the first four original news entries. Read plain or rendered titles, UTC publication dates and links. Require a title, valid date and approved destination. Reject an empty section.
- [ ] `WID-144` Prefer thumbnail, medium-large featured media then original. Retain embedded artwork on matching titles. Update online photo eligibility only on success.
- [ ] `WID-145` Ignore stale custom responses after replacement and original responses that would overwrite a new custom selection. Preserve dated data for failing sections.
- [ ] `WID-146` Record successful per-source times. Only complete success advances the front-page and edition time. Distinguish Saved, Updated and partial failure with affected section names and a five-second banner.
- [ ] `WID-147` Redraw News and Calendar. Refresh an open markets or results panel. Reset an open story reader to the first entry of its current section. Recheck tabs, scroll, timestamps and recovery after a failed refresh.
