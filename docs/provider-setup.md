# Sign-in for publisher builds

Register the publisher’s own desktop applications before building Glass. Each service is independent. Users of a configured service select **Connect** in **Settings → Accounts** and review the provider’s consent screen. Gmail starts disabled in **Plugins**.

| Build variable | Public value | Glass connection |
| --- | --- | --- |
| `GLASS_SPOTIFY_CLIENT_ID` | Spotify Web API client ID | Register `http://127.0.0.1:43817/callback`. Playlist access comes first. Playback uses a separate consent request. |
| `GLASS_DISCORD_APPLICATION_ID` | Discord application ID | Configure `http://127.0.0.1/callback` for desktop RPC. Glass requests `rpc` and `identify`. |
| `GLASS_GOOGLE_CLIENT_ID` | Google Desktop app client ID | Enable Gmail API. Glass uses a local loopback port, requesting `gmail.labels` for the count or `gmail.metadata` for alerts. |

Provide these values in the build process environment before compiling. They are visible in the executable. Never put a secret, token, credential file or personal registration in these variables. The signed build fixes the defaults. Glass does not read them from the user’s environment.

Run `cargo test --frozen -p glass --bin glass publisher_clients` before the release build. This offline test checks ID handling, visible controls and saved links. An empty, missing or malformed ID leaves the [manual setup guide](accounts.html) available. Validate each intended registration on a clean Windows account before distribution. Confirm the ID field is hidden, verify the provider’s app name and permissions, and check sign-in, cancellation, restart, revocation and disconnect. Check access with a permitted non-owner account too. A correctly formatted ID alone cannot establish provider approval, production availability or successful token exchange.

Existing connections resume with their saved app ID. Publisher builds hide registration fields by default. To use an alternative registration, disconnect the service, then search Settings for **Manual app setup**. To return to the publisher default, clear the saved ID and turn manual setup off.

Bundling public IDs removes registration steps for end users. Each person still authorises access with the provider. [Spotify Personal](https://developer.spotify.com/personal/documentation/web-api/concepts/access-tiers) limits access to the owner and up to five added users. Distribution to all Spotify users requires Business approval. [Discord RPC](https://docs.discord.com/developers/topics/rpc#restrictions) restricts unapproved apps to approved testers. Verify the registration status before inviting users.
