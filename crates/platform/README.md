# Windows integration

## Current implementation

The default window restores its saved frame after a borderless fullscreen trial. Desktop mode creates a topmost bar and panel window per selected display. The primary display also gets a non-activating widget window placed at the bottom of the ordinary window stack. The two windows share a layout, hit list, graphics device and observation workers. Widget layers move into the lower window before composition. Only the bar windows count toward desktop coverage. Empty gaps pass input to the underlying applications. The installed supervisor checks coverage before temporarily hiding Explorer’s bars. Explorer keeps running. The supervisor owns **Ctrl + Alt + Shift + R** for emergency recovery. **Ctrl + Alt + Shift + G** exits the installed desktop or returns the optional preview overlay to its window. See [release and recovery](../../packaging/README.md).

### Alt+Tab lifetime

`window/alt_tab.rs` owns one WH_KEYBOARD_LL registration on a dedicated message thread while the shortcut is enabled and eligible windows are available. Windows delivers keyboard events to this callback. It checks for Tab, Alt release and cancellation, forwards unrelated input and ignores injected events. It checks Shift, Ctrl and Windows modifiers only for Tab. It sends no typed text, scan codes or raw keyboard history to the UI. The bounded in-process queue carries switch actions, timing and the initial foreground handle. WM_NULL only wakes the UI. The callback performs no storage, network, targeting or graphics work.

The desktop host checks its visibility and DWM cloaking. Target windows must still pass virtual desktop and identity checks. If foreground activation of the switcher fails, the desktop bar can present it while the original app keeps focus. Only Tab, Shift+Tab, Escape and the Alt release participate in that mode. Typing and arrow keys still go to the original app. An origin or selection change invalidates the handoff. A delayed queue, failed installation or denied passive handoff leaves later shortcuts to Windows. A chord already intercepted can be lost. Use the Switch button or toggle Alt+Tab off and on to retry. On disable, suspension, rebuild or exit the host stops accepting input and wakes the worker, whose owned handle unhooks on scope exit. There is no remapping stored in Windows. Rehearse shutdown, forced termination, competing hooks, stalled UI and elevated apps separately.

DWM supplies live images for visible whole or partial tiles. Glass requests a fresh window list on switcher entry and can draw immediately from the previous one. It reuses registrations for the same owner, clips the source and destination and releases them on dismissal. The dimension cache does not set video cadence. Regular switching uses DWM without screenshots. Optional drag rotation uses Windows Graphics Capture on one eligible window during the held gesture. Cursor capture is off. The system indicator remains under Windows control. Glass keeps one GPU frame buffer with a 4096 × 2160 pixel budget and an icon-sized or preview-sized surface. It records no video or image files. On refusal, timeout or failure, Glass returns to the upright DWM thumbnail. Applications that suspend rendering or restrict previews can appear frozen or blank. The read-only virtual desktop membership query filters enumeration and guards user actions. If membership cannot be established the target is excluded.

The application requests an ordinary, DPI-aware Win32 window. A WinRT dispatcher owns Windows Composition visuals. Direct2D and DirectWrite rasterise retained surfaces. The graphics path tries a hardware D3D11 device first, then WARP. The active adapter, quality and frame delivery require an authorised trial. The host attempts one scene rebuild on recognised device or target loss. Repeated failure can still end the preview.

The compositor handles the sampled bar wave, lift, press, icon zoom, launcher hops, panel transitions, long media titles and widget tilt. Surface redraws depend on content changes. An optional per-surface effect samples the backdrop inside the preview, applies Gaussian blur and saturation and clips to the rounded surface. An effect setup error leaves a tint-only fallback with a notice. The decoded bitmap cache holds up to 96 pictures and 8 MiB of cached pixel data. Larger valid images bypass it. These bounds exclude the source data, composition surfaces, cached icons, thumbnails and driver allocations.

During a brightness or night tint transition the renderer also holds one reference to the current decoded wallpaper, including large pictures outside the normal cache. The decoder accepts at most 16,777,216 pixels, or 64 MiB of 32-bit pixel data before driver overhead. The transition releases this reference on completion or when the wallpaper leaves the scene. Timing uses a one-shot waitable timer when available. During transitions the overlay uses the fastest configured period among animating surfaces, falling back to desktop timing. The shared icon bitmap cache is limited to 128 entries or 4 MiB. Input can wake the UI thread early.

The Windows adapter can read aggregate CPU, x64 processor name, RAM, fixed local drive space, network counters, local time, desktop wallpaper and eligible window titles. Secondary drive scans are bounded to one pending worker. Window and audio identity queries use `PROCESS_QUERY_LIMITED_INFORMATION`. DWM thumbnails are registered on demand. User actions can request activation, minimisation, movement and close. The adapter checks the target again before acting. A queued placement can succeed even when foreground activation fails.

The supervised desktop first posts `WM_CLOSE` at normal user permissions. Only access denial during a qualifying direct input event can trigger the [optional close task](../../packaging/README.md#closing-administrator-windows). The desktop consumes the gesture once. A worker and the signed `glass-close.exe` helper verify their peers before exchanging a single, time-limited request. The helper rechecks the visible top-level window, process, thread, account, session and current desktop before posting `WM_CLOSE`. It rejects changed targets, critical processes, Explorer and Glass itself. A successful post only means the request was queued.

The app catalogue enumerates local Start menu shortcuts. It accepts direct local executable targets without arguments, ignores custom shortcut icon locations and rechecks the file identity before launch. Shell activation also handles fixed Windows destinations in the menus. The installed package offers optional launch at sign-in through a Windows startup task. Explorer remains the Windows shell.

`session.rs` reads the local logon name on demand. Confirmed power actions require the supervised desktop. Lock and sign-out use the current Windows session. Sleep, restart and shut down temporarily enable the shutdown privilege if the process already has it, then request restoration of the previous privilege state. The code uses no forced application closure or elevation. Windows can deny a request. Test actual session transitions only in an authorised disposable environment.

Media observations and audio matching run on a dedicated worker. The current media session controls the track, metadata, cover art, transport and timeline. Player volume requires an unambiguous audio target. Changes to the session or output invalidate older commands. Local playback accepts one to sixteen explicitly selected files. The media worker reads the supplied thumbnail for the displayed item when available. Test replacement, completion, seeks, stale replies and decode failures with local audio, Spotify and Firefox.

The Quick Settings mixer enumerates Windows Core Audio sessions only while open. App requests carry a session-specific ID. Before writing, recheck the endpoint, session instance, process ID and creation time. Closing or reopening invalidates pending app requests. Up to 32 pending volume and mute edits are coalesced by exact target and control. The master endpoint has a separate command path. For desktop Spotify, recognised source names also require a conventional full executable path. Nonstandard installs, multiple sessions or unresolved owners may disable the pill slider.

Optional Spotify library access uses a public client ID, browser consent, PKCE and a temporary IPv4 loopback listener. Connect requests `playlist-read-private` and `playlist-read-collaborative`. Only **Enable playback** requests `user-modify-playback-state`. Glass requests playback on the active device without transferring it. WinHTTP uses fixed Spotify hosts over HTTPS with redirects and cookies disabled. The player fetches playlist contents on demand. The public client ID and explicit pins can persist in preferences. The access token stays in memory. The fallback opens a fixed Spotify URI with a validated 22-character playlist ID.

Interactive **Connect** enables automatic restoration in packaged Glass. Of the Spotify credentials, only the refresh token is stored on disk. Windows DPAPI protects it for the current user in package LocalCache, outside Glass Setup backups. Automatic renewal cannot launch a browser. A trial build or unavailable secure store limits access to this session. Disconnect and client ID changes clear the token. Normal MSIX removal also removes the package cache.

The Discord integration uses desktop IPC with `identify` and `rpc` permission. RPC permits broad control of the client. Glass requests profile updates and voice events. It fetches the signed-in profile once per session and downloads the banner only when the profile opens. Outside calls it checks the verified Discord process’s account control for an explicit status. Unknown labels show **Connected**. Glass does not read message history. Glass saves the public application ID and opt-in state. On restart it requests silent approval from Discord desktop when available. No Discord token is saved. Unlinking disables reconnection, stops updates and releases portraits.

Gmail uses a public desktop client ID, PKCE and a temporary loopback receiver. Count-only mode requests `gmail.labels` and checks the unread inbox count every two minutes. Optional alerts use `gmail.metadata` instead. Glass reads the initial history ID and polls [inbox additions](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.history/list) every 30 seconds while active. It requests IDs, labels and counts, never headers or bodies. The cursor stays in memory. A fresh session, expired history or oversized backlog establishes a new baseline without replay. Transient errors back off. Disconnect before switching mode. The grants have separate Windows DPAPI bindings in the installed package’s LocalCache. See [Google permissions](https://developers.google.com/workspace/gmail/api/auth/scopes).

Turning off a plugin pauses its work. Disconnecting or unlinking in Glass stops local reconnection. Provider revocation is separate. A service outage, account change, expired grant or revoked permission can require manual reconnection. See the illustrated [Discord](../../docs/accounts.html#discord), [Spotify](../../docs/accounts.html#spotify) and [Gmail](../../docs/accounts.html#gmail) guides.

[Local pill data](../../docs/plugin-feed.md) is opt-in. Each paired custom pill reads a bounded UTF-8 file in the installed package’s LocalCache. Readings expire after 60 seconds. Glass never starts a helper or executes the text it receives.

The shared text clipboard adapter reads or writes at most 2,048 UTF-16 units plus a terminator. Paste is explicit. Copy and Cut write only the selection. The selected text is removed only after a successful copy. No background clipboard collection is registered. Clipboard history and supported ShareX files are accessed on demand through a separate interface.

The hardware worker selects the physical DXGI adapter with the largest dedicated memory. It queries Windows performance counters, driver-reported GPU temperature through user-mode adapter queries and optional local LibreHardwareMonitor or OpenHardwareMonitor WMI sensors. It never installs or starts a provider. CPU temperature depends on the available sensors. The worker holds a maximum of 121 timestamped readings in the application while monitoring.

Gaming mode checks the foreground client rectangle against its monitor. The worker rechecks at 500 ms idle timeouts while enabled and retains synchronisation handles for qualifying processes. Shell windows and ordinary maximised work-area windows are excluded. Brief, inaccessible or unusual fullscreen surfaces may be missed. No process injection, global hook or process termination is involved.

## Optional capabilities

The Windows UI Automation provider publishes an on-demand tree per host, including toolbar, dialog, menu and status roles. The UI thread rechecks the target before dispatch. Only focused editable fields accept text changes through normal validation. Check screen reader announcements, focus recovery, disabled controls and inactive monitors.

Alert access defaults to off. The package manifest requests the Windows userNotificationListener capability. An explicit request starts asynchronous consent on the UI thread. The adapter accepts new events under the current grant with bounded storage and duplicate suppression. It reads the source name and optional application logo without notification text. Revocation, cancellation or shutdown drops the subscription. An unpackaged executable lacks the required identity.

The public web reader accepts HTTPS on port 443 and rejects ambiguous hosts, credentials and non-public address results. Each request uses a separate direct WinHTTP session with a resolution override. The adapter requests a single destination, checks the connected peer and final URL, and refuses automatic sign-in, redirects and cookies. An unsupported option may prevent a load. Public feed responses are capped at 3,000,000 bytes, metadata pages at 1,600,000 and each remote image at 480,000. A refresh uses at most three data workers with an 8 MiB picture budget. The process limits outstanding web operations to eight, including timed-out calls still returning from Windows. These limits do not include decoded pixels or driver allocations.

Opening an article is a separate, deliberate browser handoff. The browser controls subsequent requests, resolution, redirects and credentials. Never treat the feed parser or a hostname check as proof of publisher safety. Validate the system proxy, TLS, DNS, permission and failure paths during an authorised trial.

## Offline dependency review

The entries below document the named historical checks. Recheck the current lockfile, source archives, features and licences for each release.

DEV.72–77 enabled `Foundation_Collections` for Windows media lists and `Win32_UI_Controls_Dialogs` for the native colour picker. Both are features of the locked Windows 0.62.2 binding. There is no new dependency, licence, build script or lockfile change.

The reviewed [lockfile](../../Cargo.lock) contained 25 external packages. The local archives matched their recorded checksums and the extracted sources matched the archive files. This establishes consistency with that lockfile. Independent provenance, vulnerability and release review remain separate.

DEV.60–71 enabled five additional features on the existing Windows 0.62.2 binding. WinSock supplies connection addresses, UI Accessibility supplies automation providers, ApplicationModel and UI Notifications Management supply packaged opt-in alerts, and System Time converts dated feeds with the local time zone. These features added no package, version, licence or build script to the lockfile.

DEV.80–85 enables Storage_Search on the existing binding to resolve packaged local storage. Packaged settings use LocalState. Development files remain separate. The optional measurement features select D3D11 hardware or WARP with the same dependencies.

| Direct dependency | Use |
| --- | --- |
| `windows`, `windows-core` 0.62.2 | DirectX, Composition, WinRT, native controls and COM effect interfaces. See [enabled features](Cargo.toml). |
| `windows-numerics` 0.3.1, `windows-future` 0.3.2 | Vector transforms and asynchronous media completions |
| `serde` 1.0.229, `serde_json` 1.0.151 | Typed preferences, local editions and bounded Spotify JSON responses |
| `quick-xml` 0.41.0, `base64` 0.22.1 | Bounded RSS and Atom parsing, embedded article images and PKCE encoding |

The UI crate uses only the standard library. The package metadata lists 21 packages under MIT or Apache-2.0. Both `quick-xml` and `zmij` use MIT. The `memchr` licence offers Unlicense or MIT. The `unicode-ident` licence combines MIT or Apache-2.0 with Unicode-3.0. Confirm all licences before release. Build scripts for `proc-macro2`, `quote`, `serde`, `serde_core`, `serde_json` and `zmij` check compiler support or generate configuration. The build also uses procedural macros for Serde and Windows interfaces. The application’s [build script](../app/build.rs) embeds the [Windows manifest](../app/glass.manifest) when using MSVC.

The following design requirements remain subject to the [acceptance cases](../../docs/acceptance.md).

## Ownership and lifetime

The application selects features, stores preferences and decides when a user action warrants a request. The platform reports capability state, accepts typed requests and returns results or events tagged with the target identity and generation. The UI supplies layout, drawing instructions and accessibility descriptions. Keep native handles, callbacks and unsafe bindings inside this adapter.

The window thread owns input, focus, composition targets and the message loop. Respect COM apartment and thread requirements. Move blocking discovery, image decoding and source reads off the input path. Coalesce repeated changes in bounded queues, preserving user commands and disconnects. Render on damage or during active animation. Suspend hidden work.

Unsubscribe before releasing targets. Cancel pending work on disconnect, ignore stale replies and release thumbnails, textures and audio sessions on their owning threads. Rebuild from current state after sleep, display changes, Explorer restart or graphics device loss. Report denied, missing and temporarily unavailable capabilities distinctly.

## Desktop and applications

| Surface | Candidate and failure behaviour |
| --- | --- |
| Host and widgets | Start with Win32 windows, per-monitor DPI, DirectWrite and a composition backend selected by measurement. Use UI Automation for accessible controls. Clamp lost displays to a reachable work area. Yield to fullscreen apps. Keep a normal window available if overlay placement or blur fails. |
| Shell and shortcuts | Keep Explorer running and restore any hidden taskbars on exit. Glass handles Alt+Tab only during eligible running sessions. Verify preview return, installed exit and supervisor recovery separately. Retain clickable switching. Never inject into another process or modify Windows shortcut settings. |
| Launcher and dock | Discover Start entries through Shell APIs. Resolve shortcuts and packaged identities on demand. Revalidate a user-selected target before launch through its documented activation mechanism. Never interpret a pin as a command line. Offer repair for missing targets. Rank only launches made through Glass. |
| Switcher | Enumerate eligible top-level windows and reconcile lifecycle changes through out-of-context Windows events. Revalidate identity before activating, minimising, moving or requesting a normal close at the user's direction. Respect foreground restrictions. Use DWM thumbnails while visible, falling back to the app icon and title for unavailable previews. |
| Meters | Sample CPU, memory, drive space and network counters only while needed. Discard invalid deltas after counter resets. Mark disconnected or inaccessible devices unavailable. |

## Media and controls

Use Windows Global System Media Transport Controls to follow the current session or an explicitly selected player. Subscribe to metadata, playback and timeline changes. Project elapsed time locally. Show title, artist and artwork when supplied. Enable only advertised commands. Test Spotify and Firefox together. Firefox chooses its media session. Avoid inferring a complete tab list or seekable duration for a live stream.

Use Core Audio session events for the player slider. Require an unambiguous match between the chosen player and its audio session. Disable the slider on ambiguity or disconnect. Never redirect that action to master volume. A separately labelled master control operates on the selected output endpoint.

Quick Settings should use documented controls when available and otherwise open the corresponding Windows settings page. Leave third-party tray actions with their owners. The taskbar bell reads Explorer’s aggregate label and invokes that button on click. It works independently of the Glass notifications list. Request notification listener access only on explicit opt-in. On refusal or revocation, show Glass alerts only. Keep the stash local with explicit paste, file import or user-initiated capture. Read clipboard history only on request. Check Discord consent and unlink independently of audio volume controls.

## Data and verification

Use local time and region-specific holiday data. Start news offline. Fetch approved public feeds only after opt-in. Validate destinations and redirects, bound response and decoded image sizes, and treat publisher text as untrusted. Preserve dated results independently when a feed fails. Missing artwork leaves a readable headline.

For F04–F18, record the Windows build, permissions, visible result, fallback and cleanup evidence. Repeat with a target disappearing mid-action and verify unrelated apps remain unchanged. A fallback leaves any unmet acceptance case open.
