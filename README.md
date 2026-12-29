<p align="center">
  <img src="docs/images/glass.svg" width="100%" alt="Glass — illustrated Windows taskbar with app icons, audio controls, voice chat and system readings" />
</p>

<h1 align="center">Your Windows taskbar, made personal.</h1>

<p align="center">
  Switch windows, pick the next song and see who’s talking, all from the bar.
</p>

<p align="center">
  <img src="docs/images/details.svg" width="502" alt="Private build 0.1.32 · Windows 11 x64 · Rust · MIT licence" />
</p>

<p align="center">
  <a href="https://deklol.github.io/Glass-demo/"><strong>Try the live demo ↗</strong></a> &nbsp; · &nbsp;
  <a href="#plugins"><strong>Plugins</strong></a> &nbsp; · &nbsp;
  <a href="#themes-and-motion"><strong>Themes</strong></a> &nbsp; · &nbsp;
  <a href="#install-or-update"><strong>Setup</strong></a> &nbsp; · &nbsp;
  <a href="#file-size-and-ram"><strong>Size and RAM</strong></a> &nbsp; · &nbsp;
  <a href="#about-glass"><strong>About</strong></a>
</p>

Glass is a native Windows 11 taskbar and desktop companion written in Rust. Its controls sit in small groups called **pills**. Keep the launcher and clock on your main screen, put the music player and voice channel beside a game on another display, or build a pill for something you track yourself.

## Try Glass in your browser

[**Open the interactive desktop**](https://deklol.github.io/Glass-demo/) · No installation or sign-in required.

[![Interactive HTML preview with a clock, calendar, sample newspaper, music controls and voice channel](docs/images/preview-desktop.jpg)](https://deklol.github.io/Glass-demo/)

1. **Try two windows.** Right-click Firefox, choose **New window**, then hover over Firefox to see both previews. Select **Windows** in the top toolbar to try the switcher.
2. **Try the sample call.** Click **The Lounge** on the bar. Change channels, choose a speaker or adjust a participant’s volume.
3. **Make it yours.** Open **Widgets** to add a launcher. Hold a widget to move it. Try **Customise** for colours, transparency and motion. **Reset** starts over.

The screenshots on this page come from the [HTML preview](https://github.com/deklol/Glass-demo). It uses simulated windows, calls, headlines and hardware readings. Your real accounts, Windows taskbar and system shortcuts stay untouched. The sections below describe the Windows app.

## On the taskbar

<p align="center">
  <a href="docs/images/preview-firefox.jpg"><img src="docs/images/preview-firefox.jpg" width="49%" alt="Two Firefox thumbnails side by side in the browser demo"></a>
  <a href="docs/images/preview-voice.jpg"><img src="docs/images/preview-voice.jpg" width="49%" alt="The demo voice mixer with individual volume sliders and a highlighted speaker"></a>
</p>

### Find the right window

Hover over an app for side-by-side previews. Hold <kbd>Alt</kbd> + <kbd>Tab</kbd> to switch between windows on the current desktop. Add <kbd>Shift</kbd> to go back or press <kbd>Esc</kbd> to cancel. You can keep the Windows switcher by turning off Glass switching under **Shortcuts**.

Glass asks the Windows Desktop Window Manager for live thumbnails. A video can keep playing in its preview without Glass taking a series of screenshots. Apps that block previews or stop drawing in the background may show a blank or frozen tile.

### Control what’s playing

**Now Playing** follows supported Windows media sessions, including browser video. Choose album art or the source app’s icon. When the app supplies a duration, the play button can show progress. Hover over the speaker for volume or open the mixer to turn down one app without changing the others.

For a reactive glow, open **Pills → Now Playing and alerts → Customise**. Adjust its intensity or enable local bass, mid and treble analysis. Glass can follow the playing app or fall back to all output, which may include call audio. Analysis uses playback audio in memory and leaves the microphone alone.

### Paste the file behind a ShareX link

Right-click the bar and choose **Clipboard history → ShareX → Copy file**. If ShareX put an upload URL on your clipboard, you can still paste the original image or video into a chat while the file exists locally. Hiding a ShareX entry leaves the file on disk.

### Check system activity

Open a CPU, memory, disk or network pill for a closer look. Hardware monitoring keeps a short history so you can compare a spike with the previous two minutes. The readings available depend on your hardware and drivers. CPU temperature needs a supported sensor provider.

<img src="docs/images/widgets.svg" width="100%" alt="Desktop widgets · clock, launcher, calendar and newspaper on the primary display" />

## Desktop widgets

Widgets sit behind your windows on the main screen. Press and hold to move, resize or remove one. Right-click for its settings.

- **Time and date** · Choose a clock format and adjust the type, colour and transparency.
- **Calendar** · See today, holidays and your events at a glance.
- **Quick launch** · Select **+** to search for an app, pick a frequent one or browse for a file. Rearrange the dock and tune its magnification.
- **Newspaper** · Mix RSS and Atom stories, football scores and crypto prices. Choose your feeds, show or hide the heading and adjust the background.

<img src="docs/images/appearance.svg" width="100%" alt="Make it yours" />

## Themes and motion

<p align="center">
  <a href="https://deklol.github.io/Glass-demo/#light"><img src="docs/images/preview-light.jpg" width="49%" alt="Try the Light theme with a pale desktop"></a>
  <a href="https://deklol.github.io/Glass-demo/#afterglow"><img src="docs/images/preview-afterglow.jpg" width="49%" alt="Try Afterglow over a deep red desktop"></a>
</p>
<p align="center"><a href="https://deklol.github.io/Glass-demo/#light">Try Light</a> &nbsp; · &nbsp; <a href="https://deklol.github.io/Glass-demo/#afterglow">Try Afterglow</a></p>

Start in **Settings → Appearance**. Choose **Dark** or **Light**, follow Windows with **System**, or try **Afterglow** for a bright glass rim, peach accents, mint playback glow and lavender thumbnail highlights.

- **Colour** — Pick Cobalt, Lagoon, Orchid, Ember, Sage, Rose or Graphite. Enter a hex value to change a single colour. Your overrides survive a palette change. Use the arrow beside a colour to restore it.
- **Light and transparency** — Set the hover light, playback glow, thumbnail highlight and active app indicator separately. **Backgrounds** can override every pill and widget at once. Zero opacity removes the backing, blur, rim and shadow. Switch off the override to restore individual choices.
- **Shape and movement** — Choose from 25 Start marks, tune icon magnification and spacing, or keep every group the same height. Pair **Springy** or **Calm** motion with **Relaxed**, **Normal** or **Snappy** timing.

## A different bar on each screen

Right-click the bar and open **Settings**. Search by name or description, or start with one of these pages.

| I want to… | Where to go |
| --- | --- |
| Move the launcher, resize icons or change the spacing | **Bar** · Choose an edge, alignment and icon size. Drag pills into order. |
| Show Discord on just one display | **Pills → Discord voice → Customise → Show on** · Choose your display, or **None** to hide it and retain the connection settings. |
| Give the highlights their own colours | **Appearance → Theme** · Choose **Afterglow** for peach accents on dark glass. Set the hover light, audio glow, preview highlight and active app indicator separately. |
| Make one pill transparent | **Pills** · Choose **Customise** beside that pill. Set its colour and opacity. Turn off the global override in **Backgrounds** to use individual values. |
| Hide distractions while gaming | **General → Gaming mode** · Select what disappears when an app goes full screen. The selection stays hidden until the detected app exits. |
| Connect an account or set the forecast | **Accounts** · Set up Spotify, Discord, Gmail and public GitHub activity. **Weather** has its own page for location and units. |

## Plugins

**Plugins** controls which integrations can run. **Accounts** connects services. **Pills** controls what appears on each display. For example, you can hide a voice pill without unlinking Discord. Search Settings by a feature’s name or description if you’re unsure where it lives.

| Plugin | What it adds | How to get started |
| --- | --- | --- |
| **Spotify** | Open **Now Playing → Spotify**, browse playlists, filter by title or artist and play a song or a whole playlist. | Connect in **Accounts**. Enable playback separately for an active Premium device. Windows media controls also work without this plugin. |
| **Discord voice** | See the channel, up to five stacked portraits and a count of everyone else. Speaking rings, join and leave messages, call duration and participant volumes make it easier to follow a busy call. | Authorise the Discord desktop app in **Accounts**. Open the pill for the full participant list and timer. |
| **Gmail** | See the unread count. Optional arrival alerts can detect new messages even if another message was marked read. | Enable the plugin, choose count only or **New email alerts**, then connect Google. Changing the permission can require a fresh sign-in. |
| **Codex** | See local session status and AI usage limits when available. | Open **Plugins → Codex setup and usage**. The optional status helper provides live session events. No second Codex login is needed. |
| **Local pill data** | Show a reading from a tool you already run, such as a build result or test count. | Enable the plugin and [pair a local data file](docs/plugin-feed.md) with a custom pill. |

Spotify, Discord and Codex start enabled. Gmail and Local pill data start off. Enabling a plugin does not authorise an account. Open **Settings → Accounts → Open guide** for the illustrated steps. The [offline guide](docs/accounts.html) is also in the setup kit.

## Make your own pill

The built-in plugins are compiled into Glass. The extension framework also accepts up to **eight custom JSON pills**. They use the same layout, theme, animation and per-display controls as the rest of the bar. A definition can show live values and open a supported Glass panel. It cannot run commands, load arbitrary code or sign in to a service.

This [working example](examples/pill.json) displays download and upload speeds. Clicking it opens network activity.

```json
{
  "version": 1,
  "name": "Network speeds",
  "icon": "network",
  "text": "Down {down}",
  "detail": "Up {up}",
  "width": 126,
  "open": "network"
}
```

1. Choose **Settings → Pills → Copy template** or save the example above as `network.json`.
2. Select **Import pill** and choose the file. Importing the same name again updates the definition.
3. Choose **Customise** to set its screen and tint. Select **None** to hide it while keeping its settings.

For external readings, a helper you control writes up to 1 KiB of JSON to a paired local file. Glass shows a dash when a reading reaches 60 seconds old. Hiding the pill pauses its polling. Glass never launches the helper.

[Available fields and live values](docs/pills.md#build-your-own) · [Local data format](docs/plugin-feed.md) · [Example helper](examples/pill-feed.ps1)

<img src="docs/images/setup.svg" width="100%" alt="Set up Glass" />

## Install or update

> **Private test build · Windows 11 x64**<br>
> Glass uses a locally trusted test certificate. You need the complete signed kit and its independently supplied checksums. If [Releases](https://github.com/deklol/Glass/releases) is empty, a downloadable build has yet to be published there. The browser demo works without a kit. A source ZIP cannot install Glass.

1. **Keep a way back.** Extract the kit to a local folder. A first install requires a verified restore point. For an update, keep the previous kit and select its `Release.json` when asked.
2. **Review setup.** Check the publisher and checksum of **GlassSetup.exe**. Open it as your normal Windows user. Stop if the signer is unexpected or untrusted. [Closing administrator windows](packaging/README.md#closing-administrator-windows) is optional and starts off on a fresh install.
3. **Open Glass from Start.** Launch at sign-in is optional. Enable the integrations you want in **Settings → Plugins**, then open **Accounts** to connect. The [illustrated account guide](docs/accounts.html) works offline from the kit. On GitHub, save the HTML file and open it locally.
4. **Choose when to update.** **Settings → About** offers manual checks, automatic downloads and installation when idle. [Private updates](docs/updates.md) require GitHub CLI. Use Glass Setup if administrator window closing is enabled.

## Exit, recover or uninstall

Explorer keeps running while Glass is active. Choose **Exit Glass** or use <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>G</kbd>. If Glass stops responding, use the independent recovery shortcut <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>R</kbd>. Check that the Windows taskbar has returned.

To remove Glass, turn off launch at sign-in and choose **Settings → General → Uninstall Glass → Review → Open setup**. Choose **Review removal**. If Glass cannot open the saved kit, exit and use the matching **GlassSetup.exe**. [Installation, rollback and removal guide](packaging/README.md)

Removal retains recovery copies and saved setup files. Unlink accounts before removal if desired. Any optional Codex hooks and separately trusted signing certificate have their own removal steps in the setup guide.

## File size and RAM

The **0.1.32 Windows x64 test kit** has three useful size figures. The ZIP contains the MSIX, and the MSIX contains the application. These sizes overlap.

| File | Size |
| --- | ---: |
| Compressed setup ZIP | **2.36 MiB** |
| Signed Windows package | 2.31 MiB |
| Main executable, uncompressed | 4.99 MiB |

**How much RAM does the full desktop use?** We haven’t measured the complete 0.1.32 desktop yet. An isolated offscreen test of the media pill reached **18.4 MiB** of sampled private working set and **62.6 MiB** of peak total working set. The total includes shareable pages. Neither figure predicts your desktop’s memory use.

That test submitted 480 frames in four seconds at 125% scaling. Frame preparation took **0.493 ms at the 95th percentile**. Displayed frame rate, GPU usage and latency still need a live desktop test. [Test conditions and release checklist](docs/release-checklist.md)

## How the framework works

The Windows app uses Rust and Windows Composition. The HTML demo runs separately in your browser. Glass shares rendering and motion code across the bar, panels and desktop widgets.

- **Rendering** — Direct2D and DirectWrite draw into reusable surfaces. Windows Composition handles movement. Glass releases live thumbnail registrations when the switcher closes.
- **Data** — Components share hardware readings. Hiding a pill lets Glass stop work that no other visible feature needs. Opening a detail panel can request more frequent readings.
- **Memory** — Separate caches limit decoded pictures to 96 entries or 8 MiB and icon bitmaps to 128 entries or 4 MiB, whichever limit comes first. These limits apply to those caches only.
- **Updates** — Manual checks are the default. Automatic downloads and installation when idle are optional. The updater runs on demand without adding a resident update service.

## Windows permissions and recovery

The packaged supervisor checks taskbar coverage before hiding Explorer’s bars. It attempts restoration on exit or failure. Glass runs as a normal user. Its optional signed close helper runs on demand for eligible windows. Apps can still ask you to save changes or decline to close. You can revoke the permission in **Glass Setup → Manage permission**.

The Start menu can open Windows account settings and request lock, sleep, sign out, restart and shutdown. Save work before confirming. Hardware and Windows policy determine availability. Glass temporarily requests the existing Windows shutdown privilege only when required.

Setup never imports certificates or relaxes Windows security settings. A public release still needs trusted signing and clean-machine deployment testing.

## Account access and local data

- **Spotify** requests playlist access through your browser. **Enable playback** adds [Spotify playback permission](https://developer.spotify.com/personal/documentation/web-api/reference/start-a-users-playback) separately. **Discord** uses the desktop client for voice activity and controls. In [publisher-configured builds](docs/provider-setup.md), choose **Connect**. If an ID field appears, follow the guide for that service. Never enter tokens, passwords or client secrets.
- **Gmail** checks the inbox every two minutes or checks for new arrivals every 30 seconds with optional [metadata access](https://developers.google.com/workspace/gmail/api/auth/scopes). Count-only access permits label edits. Metadata access permits headers. Glass requests IDs, labels and counts, skips message contents and makes no mailbox changes. [Remove Google access](https://myaccount.google.com/connections).
- **Saved connections** · Windows protects Spotify and Gmail refresh tokens for your account in the installed app’s local cache. Glass Setup excludes that cache from recovery copies. Discord handles its own authorisation. Glass can reconnect when the integration is active. Choose **Disconnect** or **Unlink** in **Accounts** to stop reconnection on this PC.
- **Local pill data** · A paired helper writes a plain-text snapshot. The file may outlast the reading or the pairing. Keep sensitive information out of it and share the copied path only with a trusted helper.
- **News, weather and GitHub** contact their providers when requested. Weather uses Open-Meteo and GeoNames. Review [Open-Meteo’s terms](https://open-meteo.com/en/terms) before commercial use. The public GitHub panel covers recent public events only.
- **Codex** can display locally available usage and session status. The [optional status helper](docs/accounts.html#codex) has a separate installation and removal path. **Clipboard history** reads Windows history or local ShareX records on demand.
- The installed desktop records local errors. Diagnostic trials are separate. See [Windows permissions and data handling](crates/platform/README.md).

## Build, test and package

Use the x64 MSVC toolchain, Rust 1.95 or newer with rustfmt and Clippy, and the Windows SDK. Packaging uses Windows PowerShell 5.1 and SDK 10.0.26100.0. Review the lockfile before fetching dependencies.

```powershell
cargo fetch --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --frozen -- -D warnings
cargo test --workspace --frozen
cargo build --workspace --release --bins --frozen
powershell.exe -NoProfile -NonInteractive -File .\packaging\Test-GlassPreparation.ps1 -ValidatePackage
powershell.exe -NoProfile -NonInteractive -STA -File .\packaging\Test-GlassSetup.ps1
```

The standalone executable is a windowed trial. The packaged desktop requires signed deployment. The setup checks use synthetic fixtures. Run interactive tests separately in a disposable Windows environment. Tests that change the desktop or exercise account permissions require explicit consent.

## Source map and verification guides

| Source | Responsibility |
| --- | --- |
| [Application](crates/app/README.md) | Desktop state, panels, bar, settings and widgets |
| [UI](crates/ui/README.md) | Layout, drawing, motion and accessibility |
| [Windows adapter](crates/platform/README.md) | Composition, system APIs, integrations and recovery |
| [Verification](docs/acceptance.md) | Feature inventory and historical comparison cases |
| [Trials](docs/trials.md) and [performance](docs/performance.md) | Manual checks, instrumentation and measurement criteria |

## About Glass

<img src="crates/app/assets/author.png" alt="Dek’s Habbo avatar" width="59" height="87" align="left">

Created by **Dek** · [dek.cx](https://dek.cx/) · [GitHub @deklol](https://github.com/deklol) · [X / Twitter @digitalm1nd](https://x.com/digitalm1nd)

Thanks to [fursonek](https://github.com/fursonek) for the original idea and the inspiration for the floating taskbar and window switcher.

<br clear="left">

Glass is licensed under the [MIT License](LICENSE). The licence covers this source. Third-party services and content have their own terms.
