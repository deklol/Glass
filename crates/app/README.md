# Glass application

For installation, updates, removal and recovery, follow [Glass Setup](../../packaging/README.md). Use the [trial guide](../../docs/trials.md) for an isolated window with separate preferences. The [reference checklist](../../docs/acceptance.md) preserves the original HTML comparisons and records where desktop behaviour has changed.

## Source map

| Path | Responsibility |
| --- | --- |
| `desktop.rs`, `desktop/` | Window and desktop state, rendering order, observation deadlines, local pictures and preference snapshots |
| `insights.rs`, `insights/` | Codex usage and user-requested weather and public GitHub activity |
| `input.rs`, `input/access.rs`, `drag.rs` | Local mouse, keyboard, focus, accessibility, menu routing, drag identities and release behaviour |
| `bar/` | Group layout, spacing, edge, launcher, meter and media presentation |
| `extensions.rs` | Local JSON pill definitions, permitted readings, icons and panel actions. See the [pill template](../../docs/pills.md). |
| `panels/` | Start, switcher, preferences, Home, calendar, timer, tasks, player, playlists, volume mixer, Stash and local image annotation |
| `gaming.rs`, `hardware.rs` | Temporary visibility filters, sensor history and graphs |
| `settings/` | Defaults, controls, input validation, bounded asynchronous saving and version conflicts |
| `plugins.rs` | Built-in integrations, their defaults and when to start or pause updates |
| `widgets/` | Clock, calendar, quick dock, newspaper, layout, edit mode, local editions and optional public feeds |
| [UI](../ui/README.md) | Shared drawing instructions, hit regions, appearance rules and motion |
| [Platform](../platform/README.md) | Windows rendering, observation and explicit actions |

## Installed desktop

- In Start, the footer shows the name you chose in Settings or the Windows sign-in name. If neither is available it shows **Your account**. Select it to open Windows account settings.
- Hover over a running app and select **×** on a thumbnail to request a normal close. For eligible administrator windows, enable [the optional close permission](../../packaging/README.md#closing-administrator-windows) in the matching Glass Setup kit. Applications can still ask you to save changes.
- **Power** offers Lock, Sleep, Sign out, Restart and Shut down under the packaged desktop supervisor. Check the action, save your work and confirm or choose **Cancel**. Windows policy, hardware and other apps can prevent completion.
- **Stash → Snipping Tool** opens the Windows capture interface. Open **Clipboard history** to inspect available items, including supported local ShareX captures. Treat clipboard content and copied files as private.
- Press **Ctrl + Alt + Shift + G** to exit. **Ctrl + Alt + Shift + R** asks the independent supervisor to restore the Windows bars in an emergency. Launch at sign-in is optional.
- Use **Settings → About → View updates** to compare your installed version with the private GitHub releases. Keep the matching setup kit for recovery and follow the [update guide](../../docs/updates.md) to install a newer signed build.
- To uninstall, search Settings for **Uninstall Glass → Review → Open setup**. Choose **Review uninstall** and confirm. Setup asks Glass to exit, checks the Windows taskbars and removes the optional administrator close task before uninstalling.

## Personalise the taskbar

Right-click the Glass clock and choose **Settings**. Search for a setting by its name or description.

| To change | Where to go |
| --- | --- |
| Position, height, spacing, corners and icon zoom | **Bar**. Turn off **Equal heights** to change the media pill height independently. |
| One pill | **Pills → Customise** beside its name. For an optional pill, turn on its **Show** switch first. Choose a display, set opacity and tint, or open its related controls. Choose **Show on → None** to hide it while keeping its preferences. |
| Playback buttons, audio glow and intensity | **Pills → Now Playing and alerts → Customise**. Enable **Analyse bass, mids and treble** to choose whether the glow follows the playing app. |
| A shared opacity | **Backgrounds → Override all pill and widget backgrounds**. Turn it off to return to individual values. At zero the background, rim, shadow and blur disappear together. |
| Glass, text and accent colours | **Appearance**. Choose **Dark**, **Light** or **System**, then select a palette. Pick a colour square or enter a six-digit value such as `#62EACB`. Glass can adjust displayed text to keep it legible against the solid colour. |
| Hover light, audio glow, thumbnail and Alt+Tab highlight, or active app indicator | **Appearance → Effect colours**. A colour selection changes the hue. It leaves animation, strength and audio settings alone. |

**Custom** preserves the original Glass colours. Try **Cobalt**, **Lagoon**, **Orchid**, **Ember**, **Sage**, **Rose** or **Graphite** for coordinated dark and light variants. Saved overrides stay in place when you switch palettes. Use the arrow beside a colour to restore that value, or **Reset colours** to return all Appearance colours to the selected palette. Individual pill tints and the taskbar strip are separate.

To make a pill, select **Pills → Copy template**, paste the JSON into a plain text editor, save the file and choose **Import pill**. Importing the same name updates the existing pill. Glass accepts up to eight custom pills. Each definition can use local readings and open a supported Glass panel. It cannot run code. See [Make a Glass pill](../../docs/pills.md) for the example and permitted fields. To display text from a helper you run yourself, follow [Show local data in a custom pill](../../docs/plugin-feed.md).

## Connect accounts

Manual installation and upgrades offer Spotify, Discord and Gmail before Finish. Choose **Set up** to read the steps and open a service in Glass. **Continue** skips the remaining services. An ordinary first launch can also offer Accounts. Right-click the clock and choose **Settings → Accounts** to return. Use **Manage** to review an existing connection. Only **Connected** indicates an active session.

Enable the plugin and choose a display if prompted. For an app that needs registration, select **Open guide**, follow the illustrated steps and save the public ID with **Enter**. A publisher-configured service can go straight to **Connect**. Approve only the access you want with that provider. Never enter a password, token or client secret in Glass. Spotify, Discord and Codex start enabled. Gmail and Local pill data start disabled.

- [Spotify playlists](../../docs/accounts.html#spotify) → **Connect** asks for permission to read your playlists. Installed Glass tries to reconnect after restart without opening your browser. Windows media controls work without connecting. **Enable playback** requests separate permission to start tracks on the active Spotify device.
- **Settings → Accounts → Spotify → Disconnect** stops automatic reconnection and clears the saved refresh token while keeping manually pinned playlists. Changing the Spotify client ID also clears the token.
- [Discord desktop](../../docs/accounts.html#discord) → **Connect** requests control of the local Discord desktop app for voice events and controls. Discord restricts access. Glass saves the application ID and your choice to connect. It asks Discord desktop for silent approval on restart and saves no Discord token. **Unlink** stops reconnection and updates, clears portraits and leaves the call running.
- [Gmail](../../docs/accounts.html#gmail) uses a Google Desktop app client ID. Count only checks unread mail every two minutes. Enable **New email alerts** before connecting to check for new inbox messages every 30 seconds. To switch modes, disconnect and reconnect. You can also [remove Google access](https://myaccount.google.com/connections).
- [Codex](../../docs/accounts.html#codex) uses your local Codex installation. **Plugins → Codex setup and usage** covers the ChatGPT and AI limits pills and the separate live activity helper. Disabling the plugin leaves external hooks in place.

The Gmail product icon in `assets/gmail.png` identifies the [Google service](https://about.google/intl/account/products/). Gmail and its logo are trademarks of Google LLC. The code licence does not grant rights to Google’s marks.

To hide Discord or Gmail, choose **Pills → Customise → Show on → None** beside that pill. Turning off a plugin pauses its work and keeps the saved connection. To stop reconnection, choose **Disconnect** or **Unlink** in **Accounts**.

For public GitHub activity, enter a username under **Accounts**. For weather, set your town and temperature units under **Weather**. Open the relevant panel and refresh to request data.

Installed Glass protects Spotify and Gmail refresh tokens with Windows user encryption (DPAPI) in the package’s LocalCache. Access tokens and fetched playlists stay in memory. Glass Setup excludes this cache from backups. Windows normally removes it with the package. Without secure storage, access lasts for the current session.

If a service is unavailable, wait for it to recover. You may need to choose **Connect** again if you change accounts or your permission expires or is revoked. The guides explain how to revoke permission at each provider.

## Controls during a trial

The diagnostic runner keeps Windows Alt+Tab available throughout the trial unless explicitly enabled with `-AltTab`. Settings → Appearance → Motion contains the opt-in **Rotate live window previews** switch. Enable **Scroll long titles** to adjust **Title scroll speed** from 10 to 60 logical pixels per second. A larger number is faster. The default is 24.

- Open **Settings → About → Controls and shortcuts → Open guide** for help. Press **F1** to restore the preview toolbar. **Pause preview** hides the interface and pauses local audio. Select **Reopen Glass** at the top right to bring it back. Use **Settings → About → Exit Glass** or the window close button to end the program.
- **F11** toggles full screen while windowed. **Preview → Toggle desktop overlay** requests an optional topmost bar and primary-screen widgets alongside Explorer. Empty gaps pass through. Press **Ctrl + Alt + Shift + G** to return to the ordinary window or **F11** while Glass has focus. If the emergency chord is taken, desktop mode cannot start.
- With the shortcut enabled, **Alt + Tab** opens the Glass switcher from another app in windowed or desktop mode. Hold Alt and tap Tab to advance. Add Shift to move backwards. Release Alt to select or press Escape to cancel. A quick tap can finish before Glass draws the panel. **Switch windows** in the guide opens it for filtering, keyboard navigation and mouse selection without holding a modifier.
- **Settings → Shortcuts → Use Glass for Alt + Tab** is on by default. Turn it off or exit Glass to return switching to Windows. Glass leaves Ctrl + Alt + Tab and Win shortcuts alone. F11 and Ctrl + Alt + Shift + G return to the ordinary window and leave Glass running. A paused preview, Gaming mode suppression, the annotation editor or an empty eligible window list leaves switching to Windows. Only windows on the current virtual desktop are eligible.
- Use **Ctrl + /** for Start, **Ctrl + .** for Quick Settings and **Ctrl + Shift + Y** for Stash inside Glass. The native switcher no longer uses Ctrl + Space.
- Drag Start to move the launcher. Drag a pinned icon to reorder it. Right-click an app for its pins, icon and window commands. **Original icon** removes an override. Icon choices last for this session, up to 16 MiB in total.
- Hover over a running app for a live Windows thumbnail. Drag past the threshold and release to request movement of the real window. Press **Esc** before release to cancel. The frame can tilt while the live image remains upright. A protected, minimised or suspended source may be unavailable, blank or frozen.
- In Settings, use the wheel over the sidebar or the controls to scroll them separately. With a sidebar tab focused, use the up and down arrows to change pages. **Page Up** and **Page Down** scroll panel content.
- The Appearance gallery and wallpaper panel use the same four local presets. Ronda uses the Windows desktop picture. Other presets use stock Windows files where available. Browse, brightness and night tint only affect this preview. Device and radio links open Windows Settings.
- Right-click a supported desktop program in Start, search results, the taskbar or Quick launch. **Run as administrator** starts the executable through Windows, which may prompt for approval. **Properties** opens its file properties. Packaged apps and shortcuts with command arguments may lack these options. A Windows Terminal tab belongs to its host. Choose the separate Command Prompt or PowerShell entry in Start to launch that program.
- Right-click the clock and choose **Date and time format** or open **Settings → Pills → Clock and status → Customise**. Pick Full, Short, a numeric format or Hidden. Select a 12- or 24-hour time with optional seconds, or follow General. These settings affect only the taskbar.
- Hold a widget for 470 ms to edit. Drag freely by default or turn on **Snap to grid** to align subsequent moves and resizes in 16 logical pixel steps. **Done** saves your choice. **Arrange** resets positions. Right-click a widget to change its settings.
- In Quick access, use **+** to choose an app by name, usage or file. Scroll or swipe to see more icons. Drag a pin to reorder it. A missing target shows its name and **Unavailable**. Use **+** to remove that pin or browse for its replacement.
- Click the **speaker beside the clock → Mixer**. The former Cast tile and the button beside the master slider both open the mixer. Drag an app slider, use the wheel over its rail or tab to it and use arrows. Click the speaker on a row to mute it. Scroll on the labels or press Page Up or Page Down to see more. **Back** or **Esc** returns to Quick Settings.
- The mixer lists identifiable sessions on the default multimedia output. Separate sessions for the same app are numbered. The system slider and wheel over the clock and status group change master volume. Audio changes, opening apps and activating or closing windows are real Windows actions. Outside the supervised desktop, **Power settings** opens Windows Settings.
- Click the **media artwork or title** or choose **Settings → Home panel → Player and playlists**. **Auto** follows Windows, including supported Firefox media. **Spotify** selects a unique recognised Spotify session. Both choices release local playback. The media pill wheel, speaker flyout and player slider control only the chosen player. Ambiguous or unsupported audio disables player volume.
- Choose **Spotify** to browse or filter playlists. Choose a playlist to scroll its songs or search for a title or artist. **Esc** clears the filter, then returns from songs to the playlist list. Opening a playlist never starts playback.
- For Spotify Premium, use **Enable playback** and review the additional permission in Spotify. Choose **Play playlist** or a song. Playback targets your active Spotify device, which may be another device. **Open in Spotify** is available if the API cannot show a playlist or control playback.
- Follow [Connect accounts](#connect-accounts) for the optional Spotify library. Test cancellation and expired access separately from playback. Trial builds keep Spotify access for this session only.
- Choose **Settings → General → Hardware monitor** or **Processor → Hardware**. Click a graph to expand it. **Pin to bar** keeps readings active after the panel closes. Values expire, gaps remain visible and history is limited to two minutes. A dash means the source is unavailable. CPU temperature requires a running compatible sensor provider.
- In **Settings → General**, turn on **Gaming mode** and use **Choose modules**. All pills and widgets are initially selected to hide. Fullscreen apps, including browser videos, can trigger it. Alt+Tab or leaving fullscreen keeps the selection hidden until all detected processes exit or the setting is switched off. A browser may stay running after a tab closes. The simulated fullscreen layout can be dismissed by clicking or pressing Escape.
- Open **Home** for track position, controls, local audio, tasks, timer, Stash and agenda. Select up to 16 local tracks for a temporary queue. The queue owns the player controls until released. A live stream may have no duration or seek control.
- The original preview included six temporary windows and simulated playback. These were visual references. For desktop tests, use actual eligible windows and verify that the correct target responds.
- **Settings → Bar → Monitors** controls the launcher filter. The preview simulates first and second roles. In desktop mode **Show the bar on every display** uses individual monitor identities and work areas. Try **All**, **All on main** and **Only its own** with multiple secondary screens. Turning it off keeps one primary bar with all eligible windows.
- In text fields, click to place the caret, drag to select or use Shift with the arrows. Right-click or press Shift+F10 for editing commands. Ctrl+A, Ctrl+C, Ctrl+X and Ctrl+V apply to the active field. Use **Paste link** specifically for a Spotify playlist link. Enter or Tab commits a Settings field and Escape cancels it. Tab brings offscreen Settings controls into view.
- **Quick Settings → Example devices** in a windowed trial switches the device tiles, status sound controls, background icons and mixer to examples. The four example mixer levels persist independently of Windows audio. Choosing **Return to Windows devices** restores live controls. The separate media pill still targets the selected player.
- **Settings → Notifications** offers optional Windows alerts. The development executable lacks package identity. A compatible packaged version needs explicit consent. Only a generic notice, app name and available source logo enter Glass. Stop clears these notices. Local timer and test notices are independent.

## News and data sources

- **Settings → Weather** selects a town and temperature unit. Open the weather panel and choose **Refresh** to send that town to Open-Meteo.
- **Settings → Accounts → GitHub** takes a public username. Open **Public activity** and choose **Refresh** for recent public events. This needs no password and grants no access to private repositories. Glass updates are separate.
- **AI limits** uses values reported locally by Codex. Missing usage stays blank.
- The header starts empty. **Sources** accepts a local JSON edition, RSS or Atom file. Opening a local file does not fetch remote images or article pages.
- To change a section, enter a public HTTPS RSS or Atom address. **Load and save** requests that feed. With photos on, Glass can contact image hosts. Optional metadata lookup can read article pages. Optional RSS2JSON fallback shares the feed address with that service if direct retrieval fails. Both options start off. Use public feeds without credentials or private links.
- The combined refresh has a confirmation screen. It lists publishers and optional services, including ESPN for Chelsea results, CoinGecko for GBP prices and GOV.UK for holidays. Failed sections keep their previous data. Cancelling a request discards pending changes. Opening a published story hands the checked link to the default browser.
- Saved public text and addresses reopen offline. Glass can cache up to 8,000,000 bytes of public news photos on disk. A missing or evicted photo leaves the text available. The archive is capped at 384 KiB inside the 1 MiB settings file. A storage warning means changes may only last for this session.

## Data boundaries

The packaged app stores preferences in its local app data (LocalState). The development executable uses a separate settings file. The writer uses a sibling lock and temporary file during changes. Settings, pins, Glass launch counts, recent apps, tasks and agenda entries can persist. An unreadable or unsupported file disables saving. The writer checks the on-disk revision before replacing the document. Preferences are unencrypted. Avoid entering secrets.

Selected local pictures, music, local editions, annotations and Stash contents are session data. Up to 128 browsed applications can retain a local path and file identity while present in the dock, launcher, Start, recent list or tray. A changed or missing target requires a fresh selection. Explicit paste reads clipboard text. Copy and Cut replace clipboard contents with selected text. Glass reads history on demand. Windows and ShareX manage their own stored items.

## Open implementation and verification

Compare every control against the original at the same size and theme. Check animation timing, interruptions, drag cancellation, layout, alternate displays and actual Windows results. Test the accessibility tree with a screen reader, including keyboard navigation, unavailable actions, ranges and focus after surface changes. Verify publisher formats, missing images, stale data and cancellation with explicit permission. Verify Windows switching resumes after Glass exits. Windows manages real application transitions. Glass animates its own windows and examples.

Check the [release and recovery guide](../../packaging/README.md) for current installation evidence. Verify each build’s desktop handoff, shortcut conflicts, recovery, sign-in and removal separately. A successful windowed trial establishes none of those results.
