<p align="center">
  <img src="docs/images/glass.svg" width="100%" alt="Glass — illustrated Windows taskbar with app icons, audio controls, voice chat and system readings" />
</p>

<h1 align="center">Your Windows taskbar, made personal.</h1>

<p align="center">
  Switch windows, pick the next song and see who’s talking, all from the bar.
</p>

<p align="center">
  <img src="docs/images/details.svg" width="502" alt="Private build 0.1.52 · Windows 11 x64 · Rust · MIT licence" />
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

For a reactive glow, open **Pills → Now Playing and alerts → Customise**. Adjust its intensity or enable local bass, mid and treble analysis. Now Playing keeps its chosen colour for music and video. In a linked Discord desktop call, incoming speech lights the Discord pill green. Now Playing stays dark in the call until a player reports playback. Both glows share the intensity slider. Glass analyses playback in memory and leaves the microphone alone.

### Paste the file behind a ShareX link

Right-click the bar and choose **Clipboard history → ShareX → Copy file**. If ShareX put an upload URL on your clipboard, you can still paste the original image or video into a chat while the file exists locally. Hiding a ShareX entry leaves the file on disk.

### Open Windows Notification Centre

Click the bell next to volume. A red dot appears when Explorer reports new notifications. The bell reads the count from the Windows button. It never reads or dismisses the alerts. If Windows hides the button or its label is unsupported, press <kbd>Win</kbd> + <kbd>N</kbd>.

### Check system activity

Open a CPU, memory, disk or network pill for a closer look. Hardware monitoring keeps a short history so you can compare a spike with the previous two minutes. The readings available depend on your hardware and drivers. CPU temperature needs a supported sensor provider.

<img src="docs/images/widgets.svg" width="100%" alt="Desktop widgets · clock, launcher, calendar and newspaper on the primary display" />

## Desktop widgets

Widgets sit behind your windows on the main screen. Press and hold to move, resize or remove one. Drag freely or turn on **Snap to grid** for 16-pixel alignment. Right-click for settings.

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

**Frosted** puts the first app next to Start on a translucent dock. Open Start to search. Light mode separates the dock into sections and moves status controls to the top. Dark mode brings the controls together. **Metro** uses a cool blue shelf with squarer corners and puts Start search at the bottom. Set **Appearance → Colour mode** to System, Light or Dark for these themes.

**Mac** starts with a bottom dock and **Linux** with a centred left launcher. Both keep a separate menu visible. **Drive** has instrument dials, **Modern** has a continuous rail, **Minimalist** uses a single light surface with fine dividers and **Clean** uses light cards.

Choose a theme in **Settings → Appearance**. While Settings is open, Glass keeps enabled launchers visible on each screen so you can compare themes. Close Settings to resume auto-hide. Open **Bar** to move the launcher to any edge. Glass remembers the layout for each theme. **Displays** lets you override it for an individual monitor. Choose **Default** there to follow the shared layout again.

| Mac and Linux launcher | Menu bar |
| --- | --- |
| Bottom | Top |
| Top | Bottom |
| Left or right | Choose **Top** or **Bottom** under **Menu bar edge** |

Side launchers keep icons upright and slide over windows on edge hover by default. The bottom docks in Mac, Drive, Clean, Minimalist, Frosted and Metro also hide automatically. Choose **Never** under **Hide the launcher** or **Hide the taskbar** to keep it visible.

Glass registers fixed top and side bars with Windows so maximised apps can use the space beside them. Where the hidden Explorer taskbar accounts for the bottom gap, Glass requests that space back for the session. It checks the Windows work area, allows one retry for the original strip and leaves the Windows auto-hide preference alone. When you change themes, Glass notifies only maximised apps that still fit the previous work area. If the app leaves its window there, Glass rechecks the frame and requests its new size without taking focus. On exit it releases its bars and restores work areas it still owns.

Pill panels open separately by default, leaving their buttons in place. Search Settings for **Open pill panels separately** to change this on layouts that support attached panels. Metro and Frosted use a continuous tinted surface without a white outer border.

Standard and large **Start** menus put pinned apps, recent apps and cards above a solid account and power strip. Search settings for **Show Start cards** to hide the cards. Apps opened outside Glass get the same launch bounce as an icon click. Reduced motion turns it off.

- **Colour** — Pick Cobalt, Lagoon, Orchid, Ember, Sage, Rose or Graphite. Enter a hex value to change a single colour. Your overrides survive a palette change. Use the arrow beside a colour to restore it.
- **Light and transparency** — Set the hover light, playback glow, thumbnail highlight and active app indicator separately. **Backgrounds** can override every pill and widget at once. Zero opacity removes the backing, blur, rim and shadow. Switch off the override to restore individual choices.
- **Shape and movement** — Choose from 25 Start marks, tune icon magnification and spacing, or keep every group the same height. Pair **Springy** or **Calm** motion with **Relaxed**, **Normal** or **Snappy** timing.

## A different bar on each screen

Right-click the bar and open **Settings**. Search by name or description, or start with one of these pages.

| I want to… | Where to go |
| --- | --- |
| Move the launcher, resize icons or change the spacing | **Bar** · Choose an edge, alignment and icon size. Drag pills into order. |
| Show Discord on just one display | **Pills → Discord → Customise → Show on** · Choose your display, or **None** to hide it and retain the connection settings. |
| Give the highlights their own colours | **Appearance → Theme** · Choose **Afterglow** for peach accents on dark glass. Set the hover light, audio glow, preview highlight and active app indicator separately. |
| Make one pill transparent | **Pills** · Choose **Customise** beside that pill. Set its colour and opacity. Turn off the global override in **Backgrounds** to use individual values. |
| Hide distractions while gaming | **General → Gaming mode** · Select what disappears when an app goes full screen. The selection stays hidden until the detected app exits. |
| Connect an account or set the forecast | **Accounts** · Set up Spotify, Discord, Gmail and public GitHub activity. **Weather** has its own page for location and units. |

## Plugins

**Plugins** controls which integrations can run. **Accounts** connects services. **Pills** controls what appears on each display. For example, you can hide a voice pill without unlinking Discord. Search Settings by a feature’s name or description if you’re unsure where it lives.

| Plugin | What it adds | How to get started |
| --- | --- | --- |
| **Spotify** | See album art and a white progress fill in Now Playing. Open the player to browse the current playlist, search songs, shuffle, repeat or open Spotify. | Choose **Connect** in **Accounts**. Allow playback access separately for an active Premium device. Windows media controls also work without this plugin. |
| **Discord** | Click your photo to see your profile and availability. In a call, see the channel, up to five stacked portraits and a count of everyone else. Speaking rings, join and leave messages, call duration and participant volumes make it easier to follow a busy call. | Authorise the Discord desktop app in **Accounts**. Open the pill for the full participant list and timer. |
| **Gmail** | See the unread count. Optional arrival alerts can detect new messages even if another message was marked read. | Enable the plugin, choose count only or **New email alerts**, then connect Google. Changing the permission can require a fresh sign-in. |
| **Codex** | See local session status and AI usage limits when available. | Open **Plugins → Codex setup and usage**. The optional status helper provides live session events. No second Codex login is needed. |
| **Local pill data** | Show a reading from a tool you already run, such as a build result or test count. | Enable the plugin and [pair a local data file](docs/plugin-feed.md) with a custom pill. |

Spotify, Discord and Codex start enabled. Gmail and Local pill data start off. In this build, choose **Connect** beside Spotify or Discord in **Settings → Accounts**. Each person signs in to their own account. Provider restrictions can limit access to approved testers. Gmail has a separate illustrated setup guide.

## Make your own pill

The built-in plugins are compiled into Glass. The extension framework also accepts up to **eight custom JSON pills**. They use the same layout, theme, animation and per-display controls as the rest of the bar. A definition can show live values and open a supported Glass panel. It cannot run commands, load arbitrary code or sign in to a service.

This [working example](examples/pill.json) displays download and upload speeds. Clicking it opens network activity. The [local dashboard example](examples/dashboard.json) also shows how to give a pill its own popout with live readings and shortcuts to controls.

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

[**Glass downloads for Windows 11 x64**](https://github.com/deklol/Glass/releases) · Private test builds

- **Installer** adds Glass to your Start menu, offers sign-in startup and supports in-app updates.
- **Portable** runs the desktop bar without installation. Exit any running Glass first. Extract the ZIP into a writable local folder and open **Glass-Portable.exe**. Keep the **Data** folder private. [Portable guide](packaging/Portable.txt)

> **Private test build · Windows 11 x64**<br>
> This build uses a locally trusted test certificate. A public release still needs a trusted publisher signature. Visit the [browser demo](https://deklol.github.io/Glass-demo/) to explore Glass without installing it.

**Already running Glass?** Open **Settings → About → Check now**. Choose **Download** and then **Restart Glass**. This closes Glass and clears any running Glass timer. Windows stays running.

1. **Get started.** Verify the signed ZIP from the [private release](https://github.com/deklol/Glass/releases/latest), extract the entire folder, and open **GlassSetup.exe**. Stop if the signer is unexpected or untrusted.
2. **Choose your preferences.** Start at sign-in is checked on a fresh installation. Manual upgrades show your existing preference. [Closing administrator windows](packaging/README.md#closing-administrator-windows) is optional.
3. **Review and install.** On first install, Setup offers to create a Windows restore point. You can use a recent manual point or skip it. Glass always saves its own recovery files. Upgrades back up the existing version and settings.
4. **Connect your apps.** Select **Open Glass** beside Spotify or Discord, then **Connect**. Approve access with the provider. **Guide** opens illustrated instructions inside Setup. Choose **Set up** for Gmail or **Continue** to skip.
5. **Finish.** Leave **Launch Glass when finished** checked to start now. Revisit connections in **Settings → Accounts** and [update options](docs/updates.md) in **Settings → About**.

## Exit, recover or uninstall

Explorer keeps running while Glass is active. Choose **Exit Glass** or use <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>G</kbd>. If Glass stops responding, use the independent recovery shortcut <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>R</kbd>. Check that the Windows taskbar has returned.

Choose **Settings → About → Updates → Uninstall Glass → Review → Open setup**. Glass stays open while you review. Choose **Review uninstall** and confirm to let Setup close Glass, check the Windows taskbars and save a backup before removal. If the saved installer is unavailable, open **GlassSetup.exe** for the installed version. [Installation, rollback and removal guide](packaging/README.md)

Removal retains recovery copies and saved setup files. Unlink accounts before removal if desired. The local Setup revision can also remove a verified Glass helper for Codex when you select that option. The signing certificate has its own removal steps in the setup guide.

## File size and RAM

The **0.1.52 Windows x64 installer** contains the compressed package, which includes the application. These sizes overlap.

| File | Size |
| --- | ---: |
| Download from Glass | **2.79 MiB** |
| Standalone installer | 2.98 MiB |
| Signed Windows package | 2.72 MiB |
| Portable download | 2.49 MiB |
| Main executable, uncompressed | 5.90 MiB |

**How much RAM does the full desktop use?** We haven’t measured the complete 0.1.52 desktop yet. An isolated offscreen test of the 0.1.38 media pill reached **22.7 MiB** of sampled private working set and **66.7 MiB** of peak total working set. The total includes shareable pages. Neither figure predicts your desktop’s memory use.

That test submitted 480 frames in four seconds at 125% scaling. Frame preparation took **0.493 ms at the 95th percentile**. Displayed frame rate, GPU usage and latency still need a live desktop test. [Test conditions and release checklist](docs/release-checklist.md)

## How the framework works

The Windows app uses Rust and Windows Composition. The HTML demo runs separately in your browser. Glass shares rendering and motion code across the bar, panels and desktop widgets.

- **Rendering** — Direct2D and DirectWrite draw into reusable surfaces. Windows Composition handles movement. Glass releases live thumbnail registrations when the switcher closes.
- **Data** — Components share hardware readings. Hiding a pill lets Glass stop work that no other visible feature needs. Opening a detail panel can request more frequent readings.
- **Memory** — Separate caches limit decoded pictures to 96 entries or 8 MiB and icon bitmaps to 128 entries or 4 MiB, whichever limit comes first. These limits apply to those caches only.
- **Updates** — Glass checks daily by default. Choose **Install and restart Glass** on the notice, or **Do not disturb** to mute update alerts. **Settings → About → Updates** also offers manual checks, automatic downloads and installation when idle.

## Windows permissions and recovery

The packaged supervisor checks taskbar coverage before hiding Explorer’s bars. It attempts restoration on exit or failure. Glass runs as a normal user. Its optional signed close helper runs on demand for eligible windows. Apps can still ask you to save changes or decline to close. You can revoke the permission in **Glass Setup → Administrator window closing**.

The Start menu can open Windows account settings and request lock, sleep, sign out, restart and shutdown. Save work before confirming. Hardware and Windows policy determine availability. Glass temporarily requests the existing Windows shutdown privilege only when required.

Setup never imports certificates or relaxes Windows security settings. A public release still needs trusted signing and clean-machine deployment testing.

## Account access and local data

- **Spotify** asks to read your playlists through your browser. Current playback and playback controls require separate approval. **Discord** loads your profile and artwork in memory. It checks the desktop account button for availability outside calls and shows **Connected** if the status is unavailable. In calls it uses the desktop client for voice activity and controls. [Publisher configuration and access limits](docs/provider-setup.md) apply. Never paste a password, token or client secret into Glass.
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
