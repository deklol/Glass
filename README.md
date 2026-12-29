# Glass

A Windows 11 desktop companion built with Rust and native Windows graphics. Glass puts a customisable taskbar on each selected display, keeps desktop widgets behind your apps and uses live Windows thumbnails for switching between windows on the current desktop.

**Private test build · 0.1.28 · Windows 11 x64**

## Getting started

1. Obtain the complete signed kit and its independently supplied SHA-256 checksums. Extract the archive to a local folder and keep it for updates or recovery.
2. Check the publisher and checksum of **GlassSetup.exe**, then open it as your normal Windows user. Review the proposed action before confirming. A first installation requires a verified restore point. Sign-in launch is optional.
3. **Close administrator windows from thumbnails** is selected by default during installation and updates. Clear it to skip the optional permission. Approving it lets a signed helper run on demand for your Windows account. You can change this later in [Glass Setup → Manage permission](packaging/README.md#closing-administrator-windows).
4. Launch **Glass** from Start. Right-click the bar and choose **Settings**. Use the search box to find controls by name or description.
5. Open **Settings → Accounts** for Spotify, Discord and public GitHub activity. The [illustrated guide](docs/accounts.html) also works offline inside the kit. On GitHub, download the HTML file and open it locally. Set your town and temperature units under **Settings → Weather**.

The private kit uses a test certificate. Setup stops if Windows does not trust the publisher. Setup never imports certificates or relaxes Windows security settings. A public release needs trusted signing and a clean-machine deployment rehearsal. See [installation, updates and recovery](packaging/README.md).

## Customise Glass

- **Bar** controls the screen edge, alignment, spacing, icon size and which windows appear on each display.
- **Pills → Customise** opens the selected pill’s controls. Choose its displays, tint and opacity. Select **Show on → None** to hide the pill everywhere while keeping its settings. **Backgrounds** can override opacity for every pill and widget.
- **Appearance** offers light and dark palettes, individual colour overrides and separate colours for hover lights, audio glow, thumbnail highlights and the active app indicator. Use **Reset colours** to return to the selected palette.
- **Pills → Copy template** gives you an editable JSON definition. Save it locally, then choose **Import pill**. See [Make a Glass pill](docs/pills.md) for supported readings and actions.

## Check for updates

Open **Settings → About → View updates** to visit [private GitHub releases](https://github.com/deklol/Glass/releases). Sign in with an account that has access. Compare the version in About with the latest release. Keep your current setup kit, verify the new signed kit and [follow the update guide](docs/updates.md). Opening the releases page does not install anything.

## Using the desktop

| Task | How |
| --- | --- |
| Open apps and files | Select Start. Search your installed apps or continue to Windows file search. Select your account name to open Windows account settings. |
| Lock or power down | Open **Start → Power**. Choose Lock, Sleep, Sign out, Restart or Shut down. Save your work before confirming. Windows policy and hardware determine which requests can succeed. |
| Switch windows | Hold **Alt+Tab** and release Alt on the window you want. **Shift** reverses direction. **Esc** cancels. Disable the shortcut in Settings to keep Windows switching. |
| Close a window | Hover over a running app and select **×** on its thumbnail. With the optional permission, eligible administrator windows close without another Glass or Windows approval. The app can still ask you to save or refuse to close. |
| Control playback | In Now Playing, select Spotify to browse playlists and search songs. Playback on your active Spotify device requires Premium and separate consent. Windows media controls work independently. Find per-app volume in Quick Settings. |
| Manage widgets | Hold a widget to reposition or resize it. Add local apps to the dock, customise the clock and calendar, or select public news feeds. |
| Copy a capture | Right-click the bar and choose **Clipboard history → ShareX → Copy file**. Hiding a capture leaves the original file intact. |
| Restore the Windows taskbar | Choose **Exit Glass** or press **Ctrl+Alt+Shift+G**. The independent supervisor handles **Ctrl+Alt+Shift+R** for emergency recovery. |
| Remove Glass | Turn off startup, exit Glass and confirm the Windows taskbar has returned. Open the matching kit and select **Review removal**. Approve removal of the close task if prompted. Keep the recovery receipt private. |

Explorer continues running. The packaged supervisor checks taskbar coverage before hiding Explorer’s bars. It attempts restoration on exit or failure. The application runs with normal user permissions. The power menu temporarily requests the existing Windows shutdown privilege only for actions that require it.

## Account and data boundaries

- **Spotify** uses browser consent for playlist access. **Discord** uses the desktop client for voice activity and controls. Each integration needs its own public application ID and provider permission. Earlier Discord test builds used a fixed ID. Enter your own ID and reconnect once after upgrading. Never enter tokens, passwords or client secrets.
- After you connect, installed Glass attempts to reconnect at startup. Windows protects Spotify’s refresh token under your user profile. Discord handles its own saved authorisation. Disconnect or unlink in Settings to stop future connections. An expired or revoked permission can require signing in again. See [Spotify token renewal](https://developer.spotify.com/documentation/web-api/tutorials/refreshing-tokens) and [Discord desktop authorisation](https://docs.discord.com/developers/topics/rpc#authorize).
- **News, weather and GitHub** contact their providers when requested. Weather uses Open-Meteo and GeoNames. Review [Open-Meteo’s terms](https://open-meteo.com/en/terms) before commercial use. The public GitHub panel covers recent public events only.
- **Codex** can display locally available usage and session status. The optional local hook has a separate installation and removal path. **Clipboard history** reads Windows history or local ShareX records on demand.
- The installed desktop records local errors. Diagnostic trials are separate. See [Windows permissions and data handling](crates/platform/README.md).

## Build and verify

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

| Source | Responsibility |
| --- | --- |
| [Application](crates/app/README.md) | Desktop state, panels, bar, settings and widgets |
| [UI](crates/ui/README.md) | Layout, drawing, motion and accessibility |
| [Windows adapter](crates/platform/README.md) | Composition, system APIs, integrations and recovery |
| [Verification](docs/acceptance.md) | Feature inventory and historical comparison cases |
| [Trials](docs/trials.md) and [performance](docs/performance.md) | Manual checks, instrumentation and measurement criteria |

Glass is licensed under the [MIT License](LICENSE). The licence covers this source. Third-party services and content have their own terms.
