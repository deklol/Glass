//! Signed-in Discord account outside a voice channel.
use super::{
    Rect, Snapshot, View, VoiceView, accent, logo, mix, portrait, state_label, text_width,
};
use glass_platform::discord::{Presence, Profile};

pub(super) fn idle_profile(s: &Snapshot) -> Option<&Profile> {
    s.profile.as_deref().filter(|_| s.connected && !s.in_voice)
}

fn status_mark(v: &mut View, r: Rect, presence: Presence, background: u32) {
    let size = r.width;
    let radius = size * 0.5;
    let color = match presence {
        Presence::Online => 0x23a55a,
        Presence::Away => 0xf0b232,
        Presence::Busy => 0xf23f43,
        Presence::Invisible | Presence::Offline => 0x9099a6,
    };
    v.rect(r, radius, color, 1.);
    match presence {
        Presence::Online => {}
        Presence::Away => {
            let cut = size * 0.72;
            v.rect(
                r.at(-size * 0.09, -size * 0.09, cut, cut),
                cut * 0.5,
                background,
                1.,
            );
        }
        Presence::Busy => v.rect(
            r.at(size * 0.18, size * 0.39, size * 0.64, size * 0.22),
            size * 0.11,
            background,
            1.,
        ),
        Presence::Invisible | Presence::Offline => {
            v.rect(r.inset(size * 0.25), size * 0.25, background, 1.)
        }
    }
}

pub(super) fn identity(s: &Snapshot, app: Option<usize>, v: &mut View, r: Rect) {
    let Some(p) = idle_profile(s) else {
        return logo(app, v, r);
    };
    portrait(v, r, &p.user);
    if let Some(status) = s.presence {
        let size = (r.width * 0.44).clamp(8., 11.);
        let dot = r.at(r.width - size + 2., r.height - size + 2., size, size);
        v.rect(dot.inset(-1.5), size, v.base, 1.);
        status_mark(v, dot, status, v.base);
    }
}

fn member_since(id: &str) -> Option<String> {
    let id = id.parse::<u64>().ok().filter(|id| *id > 0)?;
    let seconds = ((id >> 22) + 1_420_070_400_000) / 1000;
    let t = glass_platform::sources::at_local_time(seconds)?;
    let day = crate::widgets::calendar::Date::new(t.year, t.month, t.day)?;
    Some(format!("{} {} {}", day.day, day.month_name(), day.year))
}

fn badges(flags: u64) -> impl Iterator<Item = &'static str> {
    [
        (0, "Discord staff"),
        (1, "Partner"),
        (2, "HypeSquad Events"),
        (3, "Bug Hunter"),
        (6, "Bravery"),
        (7, "Brilliance"),
        (8, "Balance"),
        (9, "Early supporter"),
        (14, "Bug Hunter II"),
        (17, "Early verified developer"),
        (18, "Moderator alumni"),
    ]
    .into_iter()
    .filter_map(move |(bit, name)| (flags & (1u64 << bit) != 0).then_some(name))
}

fn badge_rows(flags: u64) -> Vec<String> {
    if flags == 0 {
        return Vec::new();
    }
    let mut rows = Vec::new();
    let mut line = String::new();
    for label in badges(flags) {
        if !line.is_empty()
            && text_width(&line, 12., true) + text_width(label, 12., true) + 19. > 298.
        {
            rows.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push_str("  ·  ");
        }
        line.push_str(label);
    }
    if !line.is_empty() {
        rows.push(line);
    }
    rows
}

pub(super) fn profile_height(p: &Profile, launch: bool) -> f32 {
    283. + badge_rows(p.public_flags).len() as f32 * 21. + if launch { 52. } else { 0. }
}

pub(super) fn profile_panel(voice: &VoiceView<'_>, p: &Profile, v: &mut View, r: Rect) {
    let s = voice.snapshot;
    let w = r.width;
    let banner = r.at(13., 13., w - 26., 96.);
    let color = p.accent.unwrap_or(0x5865f2);
    if let Some(bytes) = &p.banner {
        v.photo(banner, bytes.clone(), 15., 1., 0.5);
    } else {
        v.rect(banner, 15., mix(color, 0x5865f2, 0.27), 0.85);
        v.gradient(banner, 15., mix(v.accent, 0xe2e7ff, 0.34), 0.04, 0.72);
    }
    // Keep controls readable even on user-supplied artwork.
    let brand = banner.at(12., 12., 70., 26.);
    v.rect(brand, 13., 0x101122, 0.7);
    v.center(brand, "Discord", 12., 0xffffff, true);
    let close = r.at(w - 54., 22., 32., 32.);
    v.rect(close, 10., v.base, 0.93);
    v.tool(close, '\u{e711}', "close");
    let photo = r.at(28., 70., 76., 76.);
    v.rect(photo.inset(-4.), 42., v.base, 1.);
    portrait(v, photo, &p.user);
    let label = state_label(s);
    let width = text_width(label, 12., true).ceil() + if s.presence.is_some() { 43. } else { 26. };
    let chip = r.at(w - 24. - width, 120., width, 28.);
    let surface = mix(v.base, v.ink, 0.076);
    v.rect(chip, 14., surface, 1.);
    if let Some(status) = s.presence {
        status_mark(v, chip.at(10., 7., 14., 14.), status, surface);
        v.text(chip.at(30., 0., width - 36., 28.), label, 12., v.ink, true);
    } else {
        v.center(chip, label, 12., v.ink, true);
    }
    let mut title = r.at(25., 155., w - 50., 30.);
    if let Some(tag) = &p.tag {
        let width = (text_width(tag, 11., true).ceil() + 18.).min(82.);
        let x = (text_width(&p.user.name, 22., true) + 10.).min(title.width - width);
        let badge = title.at(x, 4., width, 22.);
        v.rect(badge, 6., v.ink, 0.085);
        v.center(badge, tag, 11., v.ink, true);
        title.width = x - 6.;
    }
    v.text(title, &p.user.name, 22., v.ink, true);
    if !p.username.is_empty() {
        v.text(
            r.at(26., 186., w - 52., 20.),
            format!("@{}", p.username),
            14.,
            v.dim,
            false,
        );
    }
    let rows = badge_rows(p.public_flags);
    let details = r.at(20., 219., w - 40., 44. + rows.len() as f32 * 21.);
    v.rect(details, 13., v.ink, 0.055);
    if let Some(date) = member_since(&p.user.id) {
        v.icon(details.at(13., 11., 20., 22.), '\u{e787}', 15., v.dim);
        v.text(
            details.at(40., 0., 112., 44.),
            "Member since",
            13.,
            v.dim,
            false,
        );
        let width = text_width(&date, 13., true).ceil() + 4.;
        v.text(
            details.at(details.width - width - 12., 0., width, 44.),
            date,
            13.,
            v.ink,
            true,
        );
    }
    for (i, line) in rows.iter().enumerate() {
        v.text(
            details.at(15., 37. + i as f32 * 21., details.width - 30., 21.),
            line,
            12.,
            accent(v),
            true,
        );
    }
    if let Some(index) = voice.app {
        v.button(
            r.at(20., r.height - 60., w - 40., 40.),
            "Open Discord",
            format!("launch:{index}"),
            true,
        );
    }
}
