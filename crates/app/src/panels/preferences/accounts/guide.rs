//! Native account help. Opening a guide never starts a sign-in or launches a browser.
use super::{Account, Desktop, Row, Settings, action_row, heading, note};
use crate::panels::{chatgpt, discord, gmail, player, preferences::draw_rows, walls};
use glass_ui::view::{Rect, View};

pub(crate) struct AccountGuide {
    account: Option<Account>,
    name: &'static str,
    origin_action: &'static str,
    rows: Vec<Row>,
    source: Source,
    scroll: f32,
    query: String,
}

enum Source {
    Help,
    Spotify {
        manual: bool,
    },
    Settings {
        account: Option<Account>,
        pill: Option<&'static str>,
        display: Option<String>,
    },
}

impl AccountGuide {
    pub(crate) fn open(d: &mut Desktop, id: &str) {
        let account = Account::parse(id);
        let (name, origin_action, rows) = if let Some(account) = account {
            (
                account.plugin().name,
                account.fields().guide,
                steps(account, &d.cfg),
            )
        } else if id == "codex" {
            (crate::plugins::CODEX.name, "accounts:codex", codex_steps())
        } else {
            return;
        };
        let source = match d.panel.as_str() {
            "settings" => Source::Settings {
                account: d.selected_account,
                pill: d.selected_pill,
                display: d.selected_display.take(),
            },
            "player" => Source::Spotify {
                manual: d.player.submit() == Some("connect"),
            },
            "guide" if d.account_guide.is_none() => Source::Help,
            _ => return,
        };
        let guide = Self {
            account,
            name,
            origin_action,
            rows,
            source,
            scroll: d.scroll,
            query: std::mem::take(&mut d.query),
        };
        d.open("guide");
        d.account_guide = Some(guide);
        d.pending_focus = Some("guideBack".into());
    }

    pub(crate) fn back(self, d: &mut Desktop) {
        match self.source {
            Source::Help => d.open("guide"),
            Source::Settings {
                account,
                pill,
                display,
            } => {
                d.open("settings");
                d.selected_account = account;
                d.selected_pill = pill;
                d.selected_display = display.filter(|key| d.cfg.connected(key));
            }
            Source::Spotify { manual } => {
                d.open("player");
                d.player
                    .restore_library(manual && d.cfg.default_client("spotifyApp").is_none());
            }
        }
        d.query = self.query;
        d.scroll = self.scroll;
        d.pending_focus = Some(self.origin_action.into());
    }

    pub(crate) fn draw(&self, d: &Desktop, v: &mut View, r: Rect) -> f32 {
        let header = r.at(14., 12., r.width - 28., 32.);
        v.button(header.at(0., 0., 62., 32.), "Back", "guideBack", false);
        v.center(
            header.at(66., 0., header.width - 104., 32.),
            format!("{} setup", self.name),
            16.,
            v.ink,
            true,
        );
        v.tool(
            header.at(header.width - 32., 0., 32., 32.),
            '\u{e711}',
            "close",
        );
        if v.collect_access {
            v.labels
                .insert("guideBack".into(), "Back from setup guide".into());
        }
        let viewport = r.at(16., 54., r.width - 38., (r.height - 66.).max(1.));
        // Scroll the diagram with the guide so short windows keep usable text space.
        let diagram = 94.;
        let offset = (diagram - d.scroll).max(0.);
        if offset > 0. {
            let outer = v.current_clip();
            v.clip(Some(outer.map_or(viewport, |c| c.intersection(viewport))));
            self.diagram(
                d,
                v,
                viewport.at(0., -d.scroll, viewport.width, diagram - 10.),
            );
            v.clip(outer);
        }
        let rows = draw_rows(
            v,
            viewport.at(
                0.,
                offset,
                viewport.width,
                (viewport.height - offset).max(1.),
            ),
            &d.cfg,
            &self.rows,
            (d.scroll - diagram).max(0.),
            ("", &d.draft),
            &walls::Pictures::default(),
        );
        rows + diagram - offset
    }

    fn diagram(&self, d: &Desktop, v: &mut View, r: Rect) {
        let manual = self
            .account
            .is_some_and(|a| d.cfg.sign_in_client(a.fields().client).is_empty());
        let (review, result, glyph) = match self.account {
            Some(Account::Spotify) => ("Review access", "Playlists", '\u{e8d6}'),
            Some(Account::Discord) => ("Authorise", "Voice channel", '\u{e720}'),
            Some(Account::Gmail) => ("Google consent", "Inbox count", '\u{e715}'),
            None => ("Enable plugin", "AI usage", '\u{e9d2}'),
        };
        let start = if manual {
            "Public ID"
        } else if self.account.is_none() {
            "Sign in"
        } else {
            "Connect"
        };
        let width = (r.width - 40.) / 3.;
        for (i, label) in [start, review, result].into_iter().enumerate() {
            let cell = r.at((width + 20.) * i as f32, 0., width, r.height);
            v.rect(cell, 14., v.ink, 0.055);
            if i > 0 {
                v.icon(cell.at(-20., 0., 20., r.height), '\u{e76c}', 12., v.dim);
            }
            let mark = cell.at((width - 30.) * 0.5, 13., 30., 30.);
            match i {
                0 => match self.account {
                    Some(Account::Spotify) => player::spotify_mark(v, mark),
                    Some(Account::Discord) => discord::logo(d.apps.position("Discord"), v, mark),
                    Some(Account::Gmail) => gmail::logo(v, mark, 5.),
                    None => chatgpt::logo(v, mark, d.apps.position("ChatGPT")),
                },
                1 => {
                    v.outline(mark, 6., v.dim, 0.85, 1.);
                    v.icon(mark, '\u{e73e}', 17., v.accent_text());
                }
                _ => {
                    let pill = mark.at(-17., 0., 64., 30.);
                    v.rect(pill, 15., v.accent, 0.18);
                    v.icon(pill.at(6., 0., 20., 30.), glyph, 15., v.ink);
                    for (y, w) in [(10., 24.), (17., 16.)] {
                        v.rect(pill.at(30., y, w, 3.), 1.5, v.ink, 0.75);
                    }
                }
            }
            v.center(
                cell.at(2., 49., width - 4., 24.),
                label,
                if width < 112. { 10. } else { 12. },
                v.ink,
                true,
            );
        }
    }
}

fn steps(account: Account, cfg: &Settings) -> Vec<Row> {
    let name = account.plugin().name;
    let mut rows = vec![heading("1. Choose access"), note(account.permission())];
    if account == Account::Gmail {
        rows.push(note("Choose New email alerts before connecting. To change this later, disconnect and sign in again."));
    }
    if cfg.sign_in_client(account.fields().client).is_empty() {
        rows.push(heading("2. Register your app"));
        rows.push(note("Only the public ID belongs in Glass. Never paste passwords, secrets, tokens or credential files."));
        match account {
            Account::Spotify => rows.extend([
                note("In the Spotify Developer Dashboard, create an app, give it a name and description and select Web API. Registration requires Premium."),
                note("In Redirect URIs, add this address exactly and save. Leave it closed until sign-in."),
                note(glass_platform::spotify::REDIRECT_URI),
                note("Copy all 32 characters of the Client ID. Paste it into Spotify client ID in Glass and press Enter."),
            ]),
            Account::Discord => rows.extend([
                note("Sign in to the Discord Developer Portal with your desktop account. Create an application, then open OAuth2 → Redirects. Add this address and save."),
                note(glass_platform::discord::REDIRECT_URI),
                note("Under General Information, copy Application ID. Paste it into Discord application ID in Glass and press Enter. Discord restricts desktop access even for registered apps."),
            ]),
            Account::Gmail => rows.extend([
                note("Open Google Cloud clients from Gmail setup. Select a project you control and enable Gmail API in the API library."),
                note("In Google Auth Platform → Branding, enter an app name, support email and contact details. For personal Gmail, choose External. In Testing, add your Gmail address under Audience → Test users."),
                note("Under Data Access, add gmail.labels for counts or gmail.metadata for alerts, then save. Under Clients, choose Create client → Desktop app."),
                note("Copy the Client ID ending in .apps.googleusercontent.com. Paste it into Desktop app client ID in Glass and press Enter."),
            ]),
        }
        rows.push(heading("3. Connect"));
    } else {
        rows.push(heading("2. Connect"));
    }
    rows.push(note(match account {
        Account::Spotify => "Choose Connect. Check the app and account on accounts.spotify.com before agreeing. Keep Glass open. Browse under Now Playing → Spotify. Playback controls require separate approval, Premium and an active device.",
        Account::Discord => "Keep Discord desktop open. Choose Connect, check the app and account, then review desktop access. Open the pill for your profile or join a call to see who’s speaking.",
        Account::Gmail => "Choose Connect. Check the app, Google account and requested permission before agreeing. Check the Gmail pill for the unread count. Alerts start after the first inbox check.",
    }));
    rows.push(heading("Remove access"));
    rows.push(note(account.undo()));
    rows.push(action_row(&format!("setupAccount:{}", account.id()), name));
    rows
}

fn codex_steps() -> Vec<Row> {
    vec![
        heading("1. Connect locally"),
        note(
            "Sign in to the Codex desktop app and official Codex CLI. Keep the desktop app running. Enable Codex under Plugins. Glass needs no extra sign-in or API key.",
        ),
        heading("2. Choose what appears"),
        note(
            "Enable ChatGPT for recent threads and AI limits for usage under Pills. Choose Customise → Show on for each. Titles, previews and available limits come from the local CLI and may be visible on screen.",
        ),
        heading("3. Optional live activity"),
        note(
            "The separate helper can receive prompt and reply text. It sends only session and turn IDs and the event type to Glass in memory. Ordinary usage and thread browsing work without it.",
        ),
        note(
            "In a reviewed Glass source folder, build glass-codex with cargo build --release --frozen -p glass --example glass-codex. Verify the executable in target/release/examples and record its SHA-256 for removal.",
        ),
        note(
            "Use PowerShell 7.2 or later as your normal user. Check CODEX_HOME and preserve existing hooks. If hooks.json or the helper folder exists, stop. Run tools/Set-GlassCodexHook.ps1 with -Action Enable, -Executable set to the verified file and -Hash set to its SHA-256.",
        ),
        note(
            "Review UserPromptSubmit, Stop and Interrupt in /hooks in Codex. Trust only your verified helper. For removal, use the same script and Codex home with -Action Remove and the original -Hash.",
        ),
        note(
            "Turn on Show live Codex hook status in Glass after review. This switch controls the receiver only. Disable hooks in /hooks to stop the helper. Select the optional helper removal in Glass Setup to remove the verified hooks during uninstall.",
        ),
        action_row("settings:Codex", "Codex"),
    ]
}
