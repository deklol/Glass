//! First launch and Settings share the same optional account setup.
use super::{Desktop, Kind, Row, Session, Settings, action_row, startup_row};
use crate::plugins::{DISCORD, GMAIL, Plugin, SPOTIFY};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Account {
    Spotify,
    Discord,
    Gmail,
}

impl Account {
    const ALL: [Self; 3] = [Self::Spotify, Self::Discord, Self::Gmail];

    pub(crate) fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    fn plugin(self) -> Plugin {
        match self {
            Self::Spotify => SPOTIFY,
            Self::Discord => DISCORD,
            Self::Gmail => GMAIL,
        }
    }

    fn id(self) -> &'static str {
        self.plugin().key.trim_start_matches("plugin.")
    }

    fn saved(self, cfg: &Settings) -> bool {
        cfg.enabled(match self {
            Self::Spotify => "spotifyLink",
            Self::Discord => "discordLink",
            Self::Gmail => "gmailLink",
        })
    }

    fn connected(self, d: &Desktop) -> bool {
        match self {
            Self::Spotify => d.player.spotify.connected(),
            Self::Discord => d.discord.snapshot().connected,
            Self::Gmail => d.gmail.connected(),
        }
    }

    fn status(self, d: &Desktop) -> &'static str {
        if self.connected(d) {
            "Connected"
        } else if self == Self::Spotify && d.player.spotify.authorizing()
            || self == Self::Discord && d.discord.pending()
            || self == Self::Gmail && d.gmail.interactive()
        {
            "Waiting for approval"
        } else if self.saved(&d.cfg) {
            "Sign-in saved"
        } else {
            ""
        }
    }

    fn permission(self) -> &'static str {
        match self {
            Self::Spotify => {
                "Sign in with Spotify to browse your playlists. For your current playlist, shuffle and repeat, allow playback access in Now Playing."
            }
            Self::Discord => {
                "Open Discord on this PC and approve access to your profile and desktop app. Glass uses it to show your voice channel and who’s speaking."
            }
            Self::Gmail => {
                "Sign in with Google. Unread counts use label access, which permits edits. Optional alerts use metadata access, which permits headers. Glass checks labels, counts and message IDs without editing mail."
            }
        }
    }

    // A configured public client removes the registration step, never consent.
    // Disabled plugins, hidden voice pills and custom clients keep guided setup.
    fn direct_connect(self, cfg: &Settings) -> Option<&'static str> {
        if !cfg.enabled(self.plugin().key) {
            return None;
        }
        match self {
            Self::Spotify if cfg.default_client("spotifyApp").is_some() => Some("accounts:library"),
            Self::Discord
                if cfg.pill_active("discord") && cfg.default_client("discordApp").is_some() =>
            {
                Some("discord:connect")
            }
            _ => None,
        }
    }

    fn undo(self) -> &'static str {
        match self {
            Self::Spotify => {
                "Disconnect clears the saved sign-in on this PC. To revoke access, remove the app in Spotify’s account settings."
            }
            Self::Discord => {
                "Unlink stops voice updates without leaving the call. To revoke access, remove the app in Discord → Authorized Apps."
            }
            Self::Gmail => {
                "Disconnect clears the sign-in on this PC. To revoke access, remove the connection in your Google Account."
            }
        }
    }
}

pub(super) fn search_rows() -> impl Iterator<Item = Row> {
    Account::ALL.into_iter().map(|a| {
        action_row(
            &format!("setupAccount:{}", a.id()),
            &format!("{} setup", a.plugin().name),
        )
    })
}

fn note(text: &str) -> Row {
    Row {
        kind: Kind::Note,
        ..action_row("", text)
    }
}

fn heading(text: &str) -> Row {
    Row {
        kind: Kind::Heading,
        ..action_row("", text)
    }
}

pub(super) fn rows(d: &Desktop, session: Session) -> Vec<Row> {
    let cfg = &d.cfg;
    let controls = session.rows(cfg, d.page);
    // Reuse the normal fields and their availability checks, including publisher IDs.
    let field = |key: &str| controls.iter().find(|row| row.key == key).cloned();
    let mut rows = Vec::with_capacity(16);
    let Some(account) = d.selected_account else {
        rows.push(heading("Connect your apps"));
        rows.push(note(
            "Choose an account to connect. You can skip this and come back anytime.",
        ));
        for account in Account::ALL {
            let name = account.plugin().name;
            let status = account.status(d);
            if status.is_empty()
                && session.desktop
                && session.writable
                && let Some(request) = account.direct_connect(cfg).and_then(&field)
                && request.unavailable.is_none()
            {
                rows.push(request);
                rows.push(note(account.permission()));
                continue;
            }
            rows.push(if status.is_empty() {
                action_row(&format!("setupAccount:{}", account.id()), name)
            } else {
                action_row(
                    &format!("manageAccount:{}", account.id()),
                    &format!("{name} · {status}"),
                )
            });
        }
        rows.push(action_row("accountDone", "Finish for now"));
        if session.desktop {
            rows.push(heading("Windows permissions"));
            rows.push(startup_row(session.startup));
            rows.push(action_row("settings:Notifications", "Notifications"));
            rows.push(note("Open Glass Setup and choose Administrator window closing to change this permission. Glass runs as a standard user."));
        }
        rows.push(heading("Other connections"));
        rows.extend(field("githubUser"));
        rows.extend(field("widget:github"));
        rows.extend(field("settings:Plugins"));
        if cfg.enabled("manualClients")
            || cfg.default_client("spotifyApp").is_none()
            || cfg.default_client("discordApp").is_none()
        {
            rows.extend(field("manualClients"));
        }
        return rows;
    };

    let plugin = account.plugin();
    let saved = account.saved(cfg);
    let (client, guide, connect, disconnect) = match account {
        Account::Spotify => (
            "spotifyApp",
            "accounts:spotify",
            "accounts:library",
            "accounts:disconnect",
        ),
        Account::Discord => (
            "discordApp",
            "accounts:discord",
            "discord:connect",
            "discord:unlink",
        ),
        Account::Gmail => (
            "gmailApp",
            "accounts:gmail",
            "gmail:connect",
            "gmail:disconnect",
        ),
    };
    rows.push(action_row("accountBack", "All accounts"));
    rows.push(heading(plugin.name));
    rows.push(note(account.permission()));
    rows.push(Row {
        kind: Kind::Toggle,
        ..action_row(plugin.key, &format!("Enable {}", plugin.name))
    });
    let enabled = cfg.enabled(plugin.key);
    let needs_display = enabled && account != Account::Spotify && !cfg.pill_active(account.id());
    if !enabled && !saved {
        rows.push(note(&format!(
            "Turn on {} above to see the setup steps. You can also choose Done and return later.",
            plugin.name
        )));
    } else if needs_display {
        rows.push(action_row(
            &format!("configurePill:{}", account.id()),
            "Show this pill on a display",
        ));
        rows.push(note(
            "Choose a display, then return to Accounts to continue.",
        ));
    }
    if account == Account::Spotify && d.player.spotify.authorizing() {
        rows.push(action_row(
            "accounts:cancel",
            "Waiting for Spotify approval",
        ));
    } else if saved || account.connected(d) {
        rows.push(heading(account.status(d)));
        if account == Account::Spotify && enabled {
            rows.push(action_row(connect, "Spotify library"));
        }
        rows.extend(field(disconnect));
        rows.push(note(account.undo()));
    } else if account == Account::Discord && d.discord.pending() {
        rows.push(action_row("discord:cancel", "Waiting for Discord approval"));
    } else if account == Account::Gmail && d.gmail.interactive() {
        rows.push(action_row("gmail:cancel", "Waiting for Google approval"));
    } else if enabled && !needs_display {
        let direct = account.direct_connect(cfg).is_some();
        if let Some(input) = field(client) {
            if cfg.sign_in_client(client).is_empty() {
                rows.push(heading("1. Get your public app ID"));
                rows.push(note("Open the illustrated guide, follow the registration steps and paste only the public ID below. Press Enter to save."));
            } else {
                rows.push(heading("1. Check your public app ID"));
                rows.push(note("An ID is already saved. Keep it or paste a different public ID and press Enter to save."));
            }
            rows.extend(field(guide));
            if account == Account::Gmail {
                rows.extend(field("gmail:console"));
            }
            rows.push(input);
            rows.push(heading("2. Review access"));
        } else if !direct {
            rows.push(heading("Review access"));
            rows.extend(field(guide));
        }
        if account == Account::Gmail {
            rows.extend(field("gmailAlerts"));
        }
        if let Some(mut request) = field(connect) {
            if !session.desktop || !session.writable {
                request.unavailable = Some("Use installed Glass with writable settings");
            } else if request.unavailable.is_none() && cfg.sign_in_client(client).is_empty() {
                request.unavailable = Some("Save the public app ID first");
            }
            rows.push(request);
        }
        if account == Account::Discord && !d.discord.snapshot().status.is_empty() {
            rows.push(note(d.discord.snapshot().status));
        } else if account == Account::Spotify && !d.player.spotify.message().is_empty() {
            rows.push(note(d.player.spotify.message()));
        } else if account == Account::Gmail && !d.gmail.message().is_empty() {
            rows.push(note(d.gmail.message()));
        }
    }
    rows.push(action_row("accountDone", "Finish for now"));
    rows
}

#[cfg(test)]
mod tests {
    use super::super::{Startup, Status, Update};
    use super::*;

    #[test]
    fn account_overview_only_offers_connect_for_available_bundled_clients() {
        let mut d = Desktop::new();
        d.open_accounts(None);
        let session = Session {
            desktop: true,
            writable: true,
            reduced_motion: false,
            tray: false,
            samples: false,
            alerts: Status::Off,
            startup: Startup::Portable,
            update: Update::Ready,
        };
        let home = rows(&d, session);
        let readonly = rows(
            &d,
            Session {
                writable: false,
                ..session
            },
        );
        for (client, request, setup) in [
            ("spotifyApp", "accounts:library", "setupAccount:spotify"),
            ("discordApp", "discord:connect", "setupAccount:discord"),
        ] {
            let configured = d.cfg.default_client(client).is_some();
            assert_eq!(
                home.iter()
                    .any(|row| row.key == request && row.button() == "Connect"),
                configured
            );
            assert_eq!(home.iter().any(|row| row.key == setup), !configured);
            assert!(readonly.iter().any(|row| row.key == setup));
            assert!(!home.iter().any(|row| row.key == client));
        }
        assert!(home.iter().any(|row| row.key == "setupAccount:gmail"));
        for (account, client, guide) in [
            (Account::Spotify, "spotifyApp", "accounts:spotify"),
            (Account::Discord, "discordApp", "accounts:discord"),
        ] {
            if d.cfg.default_client(client).is_some() {
                d.open_accounts(Some(account));
                let setup = rows(&d, session);
                assert_eq!(
                    setup
                        .iter()
                        .filter(|row| row.kind == Kind::Action && row.button() == "Connect")
                        .count(),
                    1
                );
                assert!(!setup.iter().any(|row| row.key == client
                    || row.key == guide
                    || row.label.contains("app ID")));
            }
        }
        d.open_accounts(None);
        d.cfg.toggle("manualClients");
        let manual = rows(&d, session);
        assert!(manual.iter().any(|row| row.key == "setupAccount:spotify"));
        assert!(manual.iter().any(|row| row.key == "setupAccount:discord"));
        assert!(!d.player.spotify.busy() && !d.discord.pending() && !d.gmail.busy());
        assert!(d.cfg.text("spotifyApp").is_empty() && d.cfg.text("discordApp").is_empty());
    }
}
