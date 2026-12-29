# Sign-in for publisher builds

Register the publisher’s own desktop applications before building Glass. Each service is independent. Users of a configured service select **Connect** in **Settings → Accounts** and review the provider’s consent screen. Gmail starts disabled in **Plugins**.

| Build variable | Public value | Glass connection |
| --- | --- | --- |
| `GLASS_SPOTIFY_CLIENT_ID` | Spotify Web API client ID | Register `http://127.0.0.1:43817/callback`. Playlist access comes first. Playback uses a separate consent request. |
| `GLASS_DISCORD_APPLICATION_ID` | Discord application ID | Configure `http://127.0.0.1/callback` for desktop RPC. Glass requests `rpc` and `identify`. |
| `GLASS_GOOGLE_CLIENT_ID` | Google Desktop app client ID | Enable Gmail API. Glass uses a local loopback port, requesting `gmail.labels` for the count or `gmail.metadata` for alerts. |

Provide these values in the build process environment before compiling. They are visible in the executable. Never put a secret, token, credential file or personal registration in these variables. The signed build fixes the defaults. Glass does not read them from the user’s environment.

Run `cargo test --frozen -p glass --bin glass publisher_clients` before the release build. This offline test checks ID handling, visible controls and saved links. An empty, missing or malformed ID leaves the [manual setup guide](accounts.html) available. Validate each intended registration on a clean Windows account before distribution. Confirm the ID field is hidden, verify the provider’s app name and permissions, and check sign-in, cancellation, restart, revocation and disconnect. Check access with a permitted non-owner account too. A correctly formatted ID alone cannot establish provider approval, production availability or successful token exchange.

Existing links resume with the ID that was saved when the user connected. To switch registrations, disconnect first and enable **Manual app setup** under **Accounts**. Enter the replacement ID or clear the field to return to the publisher default. Press **Enter**, turn manual setup off and connect again.
