<p align="center">
  <img src="docs/images/glass.svg" width="100%" alt="Glass — illustrated Windows taskbar with app icons, audio controls, voice chat and system readings" />
</p>

<h1 align="center">Your Windows taskbar, made personal.</h1>

<p align="center">
  Switch windows, pick the next song and see who’s talking, all from the bar.
</p>

<p align="center">
  <img src="docs/images/details.svg" width="502" alt="Private build 0.1.29 · Windows 11 x64 · Rust · MIT licence" />
</p>

<p align="center">
  <a href="#install-or-update"><strong>Get started</strong></a> &nbsp; · &nbsp;
  <a href="docs/pills.md"><strong>Make a pill</strong></a> &nbsp; · &nbsp;
  <a href="https://github.com/deklol/Glass/releases"><strong>Releases</strong></a>
</p>

## Why Glass?

Keep the game on one screen and the call on the other. Put Discord voice and Now Playing on your second bar, leave just the launcher and clock on your main display, and give each pill its own colour.

[Smooth](https://github.com/fursonek/smooth#what-it-does) inspired the floating bar and live window switcher. Glass puts its own spin on those ideas with small controls called **pills**. A voice pill can show who just joined. A music pill can take you straight to a song. And if you want a pill we haven’t built, [you can make one](docs/pills.md) with a text editor.

**🎧 &nbsp; Pick the next track**<br>
Open **Now Playing → Spotify**, choose a playlist and search by song or artist. Play a single track or the whole list on your active Spotify Premium device. Windows media controls also work with supported browser video. Open the mixer to turn down a game without changing the call volume.

**🎙️ &nbsp; See who’s speaking**<br>
Discord voice shows the channel and a stack of portraits. The speaker comes forward while the other faces stay put. Open the pill for the participant list, call duration and individual volume controls.

**📎 &nbsp; Paste the file behind the link**<br>
Right-click the bar and choose **Clipboard history → ShareX → Copy file**. Even if your clipboard holds an upload URL, Glass can copy the original screenshot or video while the local file still exists. Hiding an entry leaves the file on disk.

**🪟 &nbsp; Find the right window**<br>
Hover over an app for side-by-side live previews. Hold <kbd>Alt</kbd> + <kbd>Tab</kbd> to switch windows on the current desktop. Add <kbd>Shift</kbd> to go back or press <kbd>Esc</kbd> to cancel. Prefer the Windows switcher? Turn off Glass switching in **Shortcuts**.

<img src="docs/images/widgets.svg" width="100%" alt="Desktop widgets · clock, launcher, calendar and newspaper on the primary display" />

### Put your desktop to work

Widgets sit behind your windows on the main screen. Press and hold to move, resize or remove one. Right-click for its settings.

- **Time and date** · Choose a clock format and adjust the type, colour and transparency.
- **Calendar** · See today, holidays and your events at a glance.
- **Quick launch** · Select **+** to search for an app, pick a frequent one or browse for a file. Rearrange the dock and tune its magnification.
- **Newspaper** · Mix RSS and Atom stories, football scores and crypto prices. Choose your feeds, show or hide the heading and adjust the background.

<img src="docs/images/appearance.svg" width="100%" alt="Make it yours" />

### A different bar on each screen

Right-click the bar and open **Settings**. Search by name or description, or start with one of these pages.

| I want to… | Where to go |
| --- | --- |
| Move the launcher, resize icons or change the spacing | **Bar** · Choose an edge, alignment and icon size. Drag pills into order. |
| Show Discord on just one display | **Pills → Discord voice → Show on** · Choose your display, or **None** to hide it and retain the connection settings. |
| Give the highlights their own colours | **Appearance → Theme** · Choose **Afterglow** for peach accents on dark glass. Set the hover light, audio glow, preview highlight and active app indicator separately. |
| Make one pill transparent | **Pills** · Choose **Customise** beside that pill. Set its colour and opacity. Turn off the global override in **Backgrounds** to use individual values. |
| Hide distractions while gaming | **General → Gaming mode** · Select what disappears when an app goes full screen. The selection stays hidden until the detected app exits. |
| Connect an account or set the forecast | **Accounts** · Set up Spotify, Discord, Gmail and public GitHub activity. **Weather** has its own page for location and units. |

### Plugins and custom pills

**Built-in plugins** · Open **Settings → Plugins** to turn Spotify, Discord or Gmail on or off. Use **Accounts** to connect or disconnect. Turning a plugin off pauses its work and keeps the saved connection.

**Gmail** · To see your unread inbox count, enable Gmail in **Plugins** and follow the [illustrated setup guide](docs/accounts.html#gmail). Google’s permission includes editing labels. Glass reads only the count and makes no changes.

**On the bar** · Want CPU and memory in one pill? Start with **Pills → Copy template**, save it as a JSON file and select **Import pill**. A pill can show live readings and open an existing Glass panel. Glass accepts up to eight custom definitions. For a live value from another app, [pair a local data file](docs/plugin-feed.md). Templates cannot execute code or sign in to accounts.

<p align="center">
  <a href="examples/pill.json"><strong>View the template</strong></a> &nbsp; · &nbsp;
  <a href="docs/pills.md#build-your-own"><strong>Build your own</strong></a> &nbsp; · &nbsp;
  <a href="crates/app/README.md"><strong>Explore all controls</strong></a>
</p>

<img src="docs/images/setup.svg" width="100%" alt="Set up Glass" />

### Install or update

> **Private test build · Windows 11 x64**<br>
> Glass uses a locally trusted test certificate. You need the complete signed kit and its independently supplied checksums. If [Releases](https://github.com/deklol/Glass/releases) is empty, a downloadable build has yet to be published there. A source ZIP cannot install Glass.

1. **Keep a way back.** Extract the kit to a local folder. A first install requires a verified restore point. For an update, keep the previous kit and select its `Release.json` when asked.
2. **Review setup.** Check the publisher and checksum of **GlassSetup.exe**. Open it as your normal Windows user. Stop if the signer is unexpected or untrusted. The optional [permission to close administrator windows](packaging/README.md#closing-administrator-windows) is selected by default. Clear it to skip that permission.
3. **Open Glass from Start.** Launch at sign-in is optional. Enable the integrations you want in **Settings → Plugins**, then open **Accounts** to connect. The [illustrated account guide](docs/accounts.html) works offline from the kit. On GitHub, save the HTML file and open it locally.
4. **Choose when to update.** **Settings → About → View updates** opens the private releases page. Compare versions and [verify the new kit](docs/updates.md). Opening the page installs nothing.

### Back to the Windows taskbar

Explorer keeps running while Glass is active. Choose **Exit Glass** or use <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>G</kbd>. If Glass stops responding, use the independent recovery shortcut <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Shift</kbd> + <kbd>R</kbd>. Check that the Windows taskbar has returned.

To remove Glass, turn off launch at sign-in, exit and open the matching setup kit. Select **Review removal** and approve removal of the optional close task if prompted. Keep your recovery receipt private. [Installation, rollback and removal guide](packaging/README.md)

---

## Under the hood

<details>
<summary><strong>Windows permissions and recovery</strong></summary>

The packaged supervisor checks taskbar coverage before hiding Explorer’s bars. It attempts restoration on exit or failure. Glass runs as a normal user. Its optional signed close helper runs on demand for eligible windows. Apps can still ask you to save changes or decline to close. You can revoke the permission in **Glass Setup → Manage permission**.

The Start menu can open Windows account settings and request lock, sleep, sign out, restart and shutdown. Save work before confirming. Hardware and Windows policy determine availability. Glass temporarily requests the existing Windows shutdown privilege only when required.

Setup never imports certificates or relaxes Windows security settings. A public release still needs trusted signing and clean-machine deployment testing.

</details>

<details>
<summary><strong>Account access and local data</strong></summary>

- **Spotify** requests playlist access through your browser. **Enable playback** adds [Spotify playback permission](https://developer.spotify.com/personal/documentation/web-api/reference/start-a-users-playback) separately. **Discord** uses the desktop client for voice activity and controls. Each integration needs its own public application ID and provider permission. Earlier Discord test builds used a fixed ID. Enter your own ID and reconnect once after upgrading. Never enter tokens, passwords or client secrets.
- **Gmail** uses a public desktop client ID and Google’s [labels permission](https://developers.google.com/workspace/gmail/api/auth/scopes). While active, the pill checks the inbox count about every two minutes. Glass never fetches email bodies, headers, senders or subjects. You can [remove Google access](https://myaccount.google.com/connections) separately.
- **Saved connections** · Windows protects Spotify and Gmail refresh tokens for your account in the installed app’s local cache. Glass Setup excludes that cache from recovery copies. Discord handles its own authorisation. Glass can reconnect when the integration is active. Choose **Disconnect** or **Unlink** in **Accounts** to stop reconnection on this PC.
- **Local pill data** · A paired helper writes a plain-text snapshot. The file may outlast the reading or the pairing. Keep sensitive information out of it and share the copied path only with a trusted helper.
- **News, weather and GitHub** contact their providers when requested. Weather uses Open-Meteo and GeoNames. Review [Open-Meteo’s terms](https://open-meteo.com/en/terms) before commercial use. The public GitHub panel covers recent public events only.
- **Codex** can display locally available usage and session status. The optional local hook has a separate installation and removal path. **Clipboard history** reads Windows history or local ShareX records on demand.
- The installed desktop records local errors. Diagnostic trials are separate. See [Windows permissions and data handling](crates/platform/README.md).

</details>

<details>
<summary><strong>Build, test and package</strong></summary>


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

</details>

<details>
<summary><strong>Source map and verification guides</strong></summary>

| Source | Responsibility |
| --- | --- |
| [Application](crates/app/README.md) | Desktop state, panels, bar, settings and widgets |
| [UI](crates/ui/README.md) | Layout, drawing, motion and accessibility |
| [Windows adapter](crates/platform/README.md) | Composition, system APIs, integrations and recovery |
| [Verification](docs/acceptance.md) | Feature inventory and historical comparison cases |
| [Trials](docs/trials.md) and [performance](docs/performance.md) | Manual checks, instrumentation and measurement criteria |

</details>

Glass is licensed under the [MIT License](LICENSE). The licence covers this source. Third-party services and content have their own terms.
