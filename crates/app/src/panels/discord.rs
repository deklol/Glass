//! Discord's visible voice roster. Participant controls always carry a stable
//! user ID, even when a join or a leave moves other rows under the pointer.
mod profile;
use super::Desktop;
use glass_platform::{
    discord::{Member, Snapshot},
    text_width,
};
use glass_ui::{
    style::mix,
    view::{Rect, View, wrap},
};
use profile::{identity, idle_profile, profile_height, profile_panel};

const HEADER: f32 = 76.;
const FOOTER: f32 = 65.;
const ROW: f32 = 54.;
const MESSAGE: f32 = 44.;
const GUTTER: f32 = 7.;
const MIC: char = '\u{e720}';
const HEADPHONES: char = '\u{e7f6}';

pub(crate) fn green(v: &View) -> u32 {
    if v.light_surface() {
        0x087443
    } else {
        if v.effects.rim.is_some() {
            0x60f3b7
        } else {
            0x70efb3
        }
    }
}

fn red(v: &View) -> u32 {
    if v.light_surface() {
        0xaa1f35
    } else {
        0xffacae
    }
}

// Custom accents can match the panel itself. Preserve bright preset colours
// on dark surfaces and lift dim ones toward the theme's foreground.
fn accent(v: &View) -> u32 {
    let color = v.accent_text();
    if v.light_surface() {
        return mix(color, v.ink, 0.22);
    }
    let luma = 21 * (color >> 16) + 72 * ((color >> 8) & 255) + 7 * (color & 255);
    if luma < 13_000 {
        mix(color, v.ink, 0.56)
    } else {
        color
    }
}

struct VoiceView<'a> {
    snapshot: &'a Snapshot,
    notice: &'a str,
    app: Option<usize>,
}

impl<'a> VoiceView<'a> {
    fn new(d: &'a Desktop) -> Self {
        let snapshot = d.discord.snapshot();
        Self {
            snapshot,
            notice: d.discord.label(),
            app: d.apps.position("Discord"),
        }
    }
}

pub(super) fn logo(app: Option<usize>, v: &mut View, r: Rect) {
    if let Some(index) = app {
        v.app_icon(r, -(index as isize) - 1, "Discord");
    } else {
        v.rect(r, r.width * 0.5, 0x5865f2, 1.);
        v.icon(r, HEADPHONES, r.width * 0.62, 0xffffff);
    }
}

fn portrait(v: &mut View, r: Rect, member: &Member) {
    let radius = r.width * 0.5;
    v.rect(r.inset(-1.5), radius + 1.5, v.base, 1.);
    if let Some(bytes) = &member.avatar {
        v.photo(r, bytes.clone(), radius, 1., 0.5);
    } else {
        v.rect(r, radius, 0x5865f2, 1.);
        v.center(
            r,
            member.name.chars().next().unwrap_or('?').to_string(),
            radius,
            0xffffff,
            true,
        );
    }
}

fn speaking_ring(v: &mut View, r: Rect, activity: f32) {
    if activity > 0. {
        let edge = (r.width * 0.07).min(2.) * activity;
        v.outline(r.inset(-edge), r.width * 0.5 + edge, green(v), activity, 2.);
    }
}

fn diameter(height: f32) -> f32 {
    (height - 9.).clamp(14., 24.)
}

const MAX_FACES: usize = 5;
const OVERLAP: f32 = 5.;
const FACE_GAP: f32 = 6.;
const LABEL_WIDTH: f32 = 150.;
const MAX_PROFILE_WIDTH: f32 = 105.;
const STATE_SIZE: f32 = 12.;
const AVATAR_GAP: f32 = 8.;
pub const LABEL_SHRINK: f32 = LABEL_WIDTH - 136.;

fn pile_width(count: usize, size: f32) -> f32 {
    let faces = count.min(MAX_FACES);
    let stack = faces as f32 * size - faces.saturating_sub(1) as f32 * OVERLAP;
    if count > MAX_FACES {
        stack + FACE_GAP + size
    } else {
        stack
    }
}

fn title_size(height: f32) -> f32 {
    if height < 30. { 12. } else { 12.5 }
}

pub fn pill_width(d: &Desktop, height: f32, inset: f32) -> f32 {
    measured_width(d.discord.snapshot(), d.cfg.compact_layout(), height, inset)
}

fn measured_width(voice: &Snapshot, compact: bool, height: f32, inset: f32) -> f32 {
    let size = diameter(height);
    if compact && voice.in_voice && !voice.members.is_empty() {
        return 2. * inset + 29. + pile_width(voice.members.len(), size);
    }
    let details = if voice.in_voice {
        LABEL_WIDTH + 8. + pile_width(voice.members.len(), size)
    } else {
        // Match the two rendered lines. Guard against fractional advances at display scale.
        let name = text_width(channel(voice), title_size(height), true);
        let status = text_width(state_label(voice), STATE_SIZE, false);
        (name.max(status).ceil() + 1.).min(MAX_PROFILE_WIDTH)
    };
    inset * 2. + size + AVATAR_GAP + details
}

fn avatars<'a>(v: &mut View, r: Rect, members: &'a [Member]) -> Option<&'a Member> {
    if members.len() > MAX_FACES {
        let chip = r.at(r.width - r.height, 0., r.height, r.height);
        let label = format!("+{}", members.len() - MAX_FACES);
        let scale = ((chip.width - 3.) / text_width(&label, 10.5, true).max(1.)).min(1.);
        let (grey, ink) = if v.light_surface() {
            (0xd2d3d6, 0x222326)
        } else {
            (0x55565b, 0xffffff)
        };
        v.rect(chip, chip.width * 0.5, grey, 1.);
        v.center(chip, label, 10.5 * scale, ink, true);
    }
    // Only the last seat can show someone from outside the stack.
    let (shown, hidden) = members.split_at(members.len().min(MAX_FACES));
    let speaker = hidden
        .iter()
        .find(|m| m.speaking)
        .map(|m| (MAX_FACES - 1, m))
        .or_else(|| shown.iter().enumerate().find(|(_, m)| m.speaking));
    let face = |i: usize| r.at(i as f32 * (r.height - OVERLAP), 0., r.height, r.height);
    for (i, member) in shown.iter().enumerate() {
        if speaker.is_none_or(|(slot, _)| slot != i) {
            portrait(v, face(i), member);
        }
    }
    // One highlight for the stack, so a handoff cannot leave a second fading ring.
    let activity = v.transition("voice:speaker", speaker.is_some(), v.smooth_ms());
    let (slot, member) = speaker?;
    portrait(v, face(slot), member);
    speaking_ring(v, face(slot), activity);
    Some(member)
}

fn voice_label(count: usize, speaker: Option<&Member>, notice: &str, v: &View) -> (String, u32) {
    if !notice.is_empty() {
        return (
            notice.to_owned(),
            if notice.ends_with(" joined") {
                green(v)
            } else {
                accent(v)
            },
        );
    }
    let Some(member) = speaker else {
        return (format!("{count} connected"), v.dim);
    };
    let name = member
        .name
        .split_whitespace()
        .next()
        .unwrap_or("Participant");
    (format!("{name} speaking"), green(v))
}

// Keep the verb readable while a long name moves in its own clipped lane.
fn caption(v: &mut View, r: Rect, label: &str, size: f32, ink: u32, scroll: bool) -> f32 {
    if let Some((name, action @ ("left" | "joined" | "speaking"))) = label.rsplit_once(' ')
        && text_width(label, size, false) > r.width
    {
        let tail = (text_width(action, size, false).ceil() + 1.).min(r.width);
        let lane = r.at(0., 0., (r.width - tail - 3.).max(0.), r.height);
        let travel = if scroll
            && v.motion
            && let Some(speed) = v.title_speed
        {
            v.scrolling_text(lane, name, size, ink, false);
            (text_width(name, size, false).ceil() - lane.width).max(0.) / speed.clamp(10., 60.)
        } else {
            v.text(lane, name, size, ink, false);
            0.
        };
        v.text(
            r.at(r.width - tail, 0., tail, r.height),
            action,
            size,
            ink,
            false,
        );
        travel
    } else {
        v.text(r, label, size, ink, false);
        0.
    }
}

fn channel(s: &Snapshot) -> &str {
    if s.in_voice && !s.channel.is_empty() {
        &s.channel
    } else if let Some(profile) = idle_profile(s) {
        &profile.user.name
    } else {
        "Discord"
    }
}

fn state_label(s: &Snapshot) -> &'static str {
    if s.retrying {
        "Discord"
    } else if s.connecting {
        "Connecting…"
    } else if s.connected {
        s.presence.map_or("Connected", |status| status.label())
    } else {
        "Connect"
    }
}

pub fn side_pill(d: &Desktop, v: &mut View, r: Rect) {
    let s = d.discord.snapshot();
    identity(s, d.apps.position("Discord"), v, r.at(22., 8., 20., 20.));
    v.media_title(r.at(5., 30., 54., 15.), channel(s), 11.);
    let (label, ink) = if s.in_voice {
        let size = if s.members.len() > 5 { 11.5 } else { 14. };
        let width = pile_width(s.members.len(), size);
        let speaker = avatars(
            v,
            r.at((r.width - width) * 0.5, 65., width, size),
            &s.members,
        );
        voice_label(s.members.len(), speaker, d.discord.label(), v)
    } else {
        (state_label(s).to_owned(), v.dim)
    };
    let travel = caption(v, r.at(5., 45., 54., 15.), &label, 10.5, ink, true);
    d.discord.allow_label_scroll(travel);
    if v.collect_access {
        v.labels.insert(
            "openDiscord".into(),
            format!("Discord · {} · {label}", channel(s)),
        );
    }
}

pub fn pill(d: &Desktop, v: &mut View, r: Rect, inset: f32) {
    let voice = d.discord.snapshot();
    if d.cfg.compact_layout() && voice.in_voice && !voice.members.is_empty() {
        let mid = r.height * 0.5;
        let size = diameter(r.height);
        let width = pile_width(voice.members.len(), size);
        for (i, h) in [6., 16., 10., 6.].into_iter().enumerate() {
            v.rect(
                r.at(inset + i as f32 * 4., mid - h * 0.5, 2.5, h),
                1.25,
                0x79eaca,
                1.,
            );
        }
        let speaker = avatars(
            v,
            r.at(r.width - inset - width, mid - size * 0.5, width, size),
            &voice.members,
        );
        if v.collect_access {
            let (label, _) = voice_label(voice.members.len(), speaker, d.discord.label(), v);
            v.labels.insert(
                "openDiscord".into(),
                format!("Discord voice · {} · {label}", channel(voice)),
            );
        }
        return;
    }
    let travel = draw_pill(&VoiceView::new(d), v, r, inset);
    d.discord.allow_label_scroll(travel);
}

fn draw_pill(voice: &VoiceView<'_>, v: &mut View, r: Rect, inset: f32) -> f32 {
    let mut travel = 0.;
    let s = voice.snapshot;
    let size = diameter(r.height);
    let mid = r.height * 0.5;
    let top = mid - size * 0.5;
    identity(s, voice.app, v, r.at(inset, top, size, size));
    let x = inset + size + AVATAR_GAP;
    let available = r.width - x - inset;
    let h = mid.min(16.);
    let mut text = r.at(x, mid - h, available, h);
    let label = if s.in_voice {
        let w = pile_width(s.members.len(), size);
        let speaker = avatars(v, r.at(r.width - inset - w, top, w, size), &s.members);
        text.width = (available - w - 8.).max(0.);
        let (description, ink) = voice_label(s.members.len(), speaker, voice.notice, v);
        travel = caption(
            v,
            text.at(0., h, text.width, h),
            &description,
            if h < 15. { 11. } else { 12. },
            ink,
            true,
        );
        description
    } else {
        let label = state_label(s);
        v.text(
            text.at(0., h, text.width, h),
            label,
            STATE_SIZE,
            v.dim,
            false,
        );
        if v.collect_access {
            label.into()
        } else {
            String::new()
        }
    };
    v.media_title(text, channel(s), title_size(r.height));
    if v.collect_access {
        v.labels.insert(
            "openDiscord".into(),
            format!(
                "{} · {} · {label}",
                if s.in_voice {
                    "Discord voice"
                } else {
                    "Discord"
                },
                channel(s)
            ),
        );
    }
    travel
}

fn warning(s: &Snapshot) -> f32 {
    if s.in_voice && !s.status.is_empty() {
        MESSAGE
    } else {
        0.
    }
}

pub fn height(d: &Desktop) -> f32 {
    let s = d.discord.snapshot();
    if s.in_voice {
        HEADER + warning(s) + 2. * GUTTER + ROW * s.members.len().clamp(1, 8) as f32 + FOOTER
    } else if let Some(p) = idle_profile(s) {
        profile_height(p, d.apps.position("Discord").is_some())
    } else {
        196.
    }
}

fn roster_height(height: f32, s: &Snapshot) -> f32 {
    (height - HEADER - warning(s) - FOOTER - 2. * GUTTER).max(1.)
}

pub fn page_step(height: f32, s: &Snapshot) -> f32 {
    (roster_height(height, s) / ROW).floor().max(1.) * ROW
}

fn header(voice: &VoiceView<'_>, v: &mut View, r: Rect) {
    let s = voice.snapshot;
    let w = r.width;
    let tile = r.at(21., 18., 40., 40.);
    v.rect(tile, 13., 0x6269f4, 0.15);
    logo(voice.app, v, tile.inset(4.5));
    let title = r.at(73., 15., w - if s.connecting { 191. } else { 126. }, 24.);
    v.text(title, channel(s), 19., v.ink, true);
    let second = title.at(0., 24., title.width, 20.);
    if s.in_voice {
        let total = format!("{} connected", s.members.len());
        let notice = voice.notice;
        if notice.is_empty() {
            v.text(second, total, 12., v.dim, false);
        } else {
            let count_width = text_width(&total, 12., false).ceil() + 4.;
            let left = (second.width - count_width - 6.).max(0.);
            caption(
                v,
                second.at(0., 0., left, 20.),
                notice,
                12.,
                if notice.ends_with(" joined") {
                    green(v)
                } else {
                    accent(v)
                },
                false,
            );
            v.text(
                second.at(left + 6., 0., count_width, 20.),
                total,
                12.,
                v.dim,
                false,
            );
        }
    } else {
        v.text(
            second,
            if s.connected {
                "Connected to Glass"
            } else {
                "Voice activity"
            },
            12.,
            v.dim,
            false,
        );
    }
    if s.connecting {
        v.button(
            r.at(w - 116., 21., 60., 34.),
            "Cancel",
            "discord:cancel",
            false,
        );
    }
    v.tool(r.at(w - 51., 21., 34., 34.), '\u{e711}', "close");
    v.rect(r.at(0., HEADER - 1., w, 1.), 0., v.ink, 0.11);
}

fn message(v: &mut View, r: Rect, text: &str) {
    let lines = wrap(text, r.width - 38., 12.5);
    let y = (r.height - lines.len().min(3) as f32 * 17.) * 0.5;
    for (i, line) in lines.into_iter().take(3).enumerate() {
        v.center(
            r.at(19., y + i as f32 * 17., r.width - 38., 17.),
            line,
            12.5,
            v.dim,
            false,
        );
    }
}

fn disconnected(voice: &VoiceView<'_>, v: &mut View, r: Rect) {
    let s = voice.snapshot;
    let description = match (s.status, s.connected, s.connecting) {
        ("", true, _) => "Join a voice channel in Discord to see everyone here.",
        ("", _, true) => "Waiting for Discord to authorize Glass…",
        ("", _, _) => "Connect the Discord desktop app to show voice activity.",
        (text, _, _) => text,
    };
    message(v, r.at(0., HEADER, r.width, 60.), description);
    let button = r.at((r.width - 156.) * 0.5, r.height - 54., 156., 36.);
    if s.connected || s.retrying {
        if let Some(index) = voice.app {
            v.button(button, "Open Discord", format!("launch:{index}"), true);
        }
    } else if !s.connecting {
        v.button(button, "Connect Discord", "discord:connect", true);
    }
}

fn mixer(v: &mut View, r: Rect, member: &Member) {
    let silent = member.local_mute;
    let level = super::mixer::Level::new(f32::from(member.volume) / 200., silent);
    let mute = format!("discord:mute:{}", member.id);
    let volume = format!("discord:volume:{}", member.id);
    if v.collect_access {
        let action = if silent { "Unmute" } else { "Mute" };
        v.labels
            .insert(mute.clone(), format!("{action} {} for me", member.name));
        v.labels
            .insert(volume.clone(), format!("{} volume", member.name));
    }
    let button = r.at(0., 0., 30., 32.);
    let face = v.button_face(button, &mute, false);
    v.icon(face, level.glyph, 16., if silent { red(v) } else { v.dim });
    v.button_hit(button, mute, 10.);
    let slider = r.at(36., 0., r.width - 82., 32.);
    let fill = slider.width * level.fraction;
    let ink = if v.over(slider) { accent(v) } else { v.ink };
    v.rect(slider.at(0., 14.5, slider.width, 3.), 1.5, v.ink, 0.16);
    v.rect(
        slider.at(0., 14.5, fill, 3.),
        1.5,
        ink,
        0.68 * level.opacity,
    );
    v.rect(
        slider.at(fill - 5., 11., 10., 10.),
        5.,
        ink,
        if silent { 0.65 } else { 1. },
    );
    v.hit(slider, volume);
    v.center(
        r.at(r.width - 41., 0., 41., 32.),
        format!("{}%", member.volume),
        12.,
        v.dim,
        false,
    );
}

fn voice_icon(v: &mut View, r: Rect, icon: char, off: bool, ink: u32) {
    v.icon(r, icon, 16., ink);
    if off {
        let x = r.x + r.width * 0.5;
        let y = r.y + r.height * 0.5;
        v.line(x - 7., y - 7., x + 7., y + 7., 1.6, ink);
    }
}

fn waveform(v: &mut View, r: Rect, time: f32) {
    for (i, height) in [8., 13., 17., 12., 8.].into_iter().enumerate() {
        let phase = [0., 0.44, 0.17, 0.61, 0.32][i];
        let gain = if v.motion && !v.calm {
            0.64 + 0.36 * ((time * v.speed + phase) * std::f32::consts::TAU / 0.72).cos()
        } else {
            1.
        };
        let h = height * gain;
        v.rect(
            r.at(i as f32 * 4.2, (r.height - h) * 0.5, 2., h),
            1.,
            green(v),
            1.,
        );
    }
}

fn member_row(v: &mut View, r: Rect, m: &Member, time: f32) {
    let activity = v.transition(&m.id, m.speaking, v.smooth_ms());
    if v.over(r) {
        v.rect(r, 14., v.ink, 0.05);
    }
    v.rect(r, 14., green(v), 0.08 * activity);
    let avatar = r.at(14., 10., 34., 34.);
    portrait(v, avatar, m);
    speaking_ring(v, avatar, activity);
    let right = if m.me {
        90.
    } else {
        (r.width * 0.455).clamp(120., 165.)
    };
    let title = r.at(61., 0., r.width - right - 80., r.height);
    let suffix = if m.speaking {
        26.
    } else if m.muted || m.deafened {
        21.
    } else {
        0.
    };
    let name_width = (title.width - suffix).max(1.);
    let width = if m.me || suffix > 0. {
        text_width(&m.name, 14., true).ceil().min(name_width)
    } else {
        name_width
    };
    v.text(
        title.at(0., 0., name_width, r.height),
        &m.name,
        14.,
        v.ink,
        true,
    );
    let mut x = width + 7.;
    if m.me && title.width - x - suffix >= 31. {
        v.text(title.at(x, 0., 31., r.height), "(you)", 12., v.dim, false);
        x += 37.;
    }
    let status = title.at(x, 0., 19., r.height);
    if m.speaking {
        waveform(v, status, time)
    } else if m.deafened || m.muted {
        voice_icon(
            v,
            status,
            if m.deafened { HEADPHONES } else { MIC },
            true,
            v.dim,
        )
    }
    let controls = r.at(r.width - right - 10., 11., right, 32.);
    if m.me {
        let label = if m.deafened {
            "Deafened"
        } else if m.muted {
            "Muted"
        } else if m.speaking {
            "Speaking"
        } else {
            "Listening"
        };
        v.center(
            controls,
            label,
            12.,
            if m.speaking { green(v) } else { v.dim },
            false,
        );
    } else {
        mixer(v, controls, m);
    }
}

fn roster(v: &mut View, area: Rect, members: &[Member], scroll: f32, time: f32) -> f32 {
    let height = members.len() as f32 * ROW;
    let max = (height - area.height).max(0.);
    let scroll = scroll.clamp(0., max);
    let clip = v.current_clip();
    v.clip(Some(area));
    for (index, m) in members.iter().enumerate().skip((scroll / ROW) as usize) {
        let y = index as f32 * ROW - scroll;
        if y >= area.height {
            break;
        }
        member_row(v, area.at(0., y, area.width, ROW), m, time);
    }
    if max > 0. {
        let h = (area.height * area.height / height).clamp(20_f32.min(area.height), area.height);
        v.rect(
            area.at(area.width - 3., (area.height - h) * scroll / max, 3., h),
            1.5,
            v.ink,
            0.2,
        );
    }
    v.clip(clip);
    max
}

fn footer(v: &mut View, r: Rect, s: &Snapshot, time: &str) {
    v.rect(r.at(0., 0., r.width, 1.), 0., v.ink, 0.11);
    for i in 0..4 {
        let h = 5. + 3. * i as f32;
        v.rect(r.at(23. + i as f32 * 3.8, 40. - h, 2., h), 1., green(v), 1.);
    }
    v.text(r.at(45., 13., r.width - 263., 37.), time, 13., v.dim, true);
    let controls = [
        (
            "discord:mic",
            MIC,
            s.muted,
            if s.muted {
                "Unmute microphone"
            } else {
                "Mute microphone"
            },
        ),
        (
            "discord:deafen",
            HEADPHONES,
            s.deafened,
            if s.deafened { "Undeafen" } else { "Deafen" },
        ),
        ("discord:leave", '\u{e778}', true, "Leave voice channel"),
    ];
    for (i, (action, glyph, off, label)) in controls.into_iter().enumerate() {
        let leave = i == 2;
        let button = r.at(
            r.width - 218. + 50. * i as f32,
            13.,
            if leave { 100. } else { 42. },
            37.,
        );
        let face = v.button_face(button, action, false);
        v.rect(
            face,
            12.,
            if off { 0xee5253 } else { v.ink },
            if off { 0.16 } else { 0.09 },
        );
        if leave {
            v.icon(face.at(13., 0., 22., face.height), glyph, 17., red(v));
            v.center(
                face.at(33., 0., 58., face.height),
                "Leave",
                13.,
                red(v),
                true,
            );
        } else {
            voice_icon(v, face, glyph, off, if off { red(v) } else { v.ink });
        }
        v.button_hit(button, action, 12.);
        if v.collect_access {
            v.labels.insert(action.into(), label.into());
        }
    }
}

pub fn panel(d: &Desktop, v: &mut View, r: Rect) -> f32 {
    draw_panel(
        &VoiceView::new(d),
        v,
        r,
        d.scroll,
        d.startup.elapsed().as_secs_f32(),
    )
}

fn draw_panel(voice: &VoiceView<'_>, v: &mut View, r: Rect, scroll: f32, time: f32) -> f32 {
    let s = voice.snapshot;
    if let Some(profile) = idle_profile(s) {
        profile_panel(voice, profile, v, r);
        return 0.;
    }
    header(voice, v, r);
    if !s.in_voice {
        disconnected(voice, v, r);
        return 0.;
    }
    let notice = warning(s);
    if notice > 0. {
        message(v, r.at(0., HEADER, r.width, notice), s.status);
    }
    let top = HEADER + notice + GUTTER;
    let area = r.at(10., top, r.width - 20., roster_height(r.height, s));
    let limit = roster(v, area, &s.members, scroll, time);
    footer(
        v,
        r.at(0., r.height - FOOTER, r.width, FOOTER),
        s,
        &s.elapsed(),
    );
    limit
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::{Application, Paint};

    fn members(n: usize) -> Vec<Member> {
        (0..n)
            .map(|i| {
                let mut member = Member::default();
                member.id = i.to_string();
                member.name = format!("Guest {i}");
                member.volume = 100;
                member
            })
            .collect()
    }

    #[test]
    fn page_moves_by_whole_visible_rows_after_warning_and_fixed_controls() {
        let mut state = Snapshot::default();
        state.in_voice = true;
        let normal = HEADER + FOOTER + 2. * GUTTER + ROW * 8.;
        assert_eq!(page_step(normal, &state), ROW * 8.);
        assert_eq!(page_step(normal - 1., &state), ROW * 7.);
        state.status = "Command unavailable";
        assert_eq!(page_step(normal, &state), ROW * 7.);
        assert_eq!(page_step(normal + MESSAGE, &state), ROW * 8.);
        assert_eq!(page_step(180., &state), ROW);
    }

    #[test]
    fn voice_and_controls_follow_the_configured_palette() {
        let mut d = Desktop::new();
        d.cfg = Default::default();
        let mut state = Snapshot::default();
        state.connected = true;
        state.in_voice = true;
        state.channel = "Lounge".into();
        state.members = members(2);
        state.members[0].me = true;
        state.members[1].speaking = true;
        let voice = VoiceView {
            snapshot: &state,
            notice: "Guest 2 left",
            app: None,
        };
        for (theme, system_light, light) in [
            ("Dark", true, false),
            ("Light", false, true),
            ("System", false, false),
            ("System", true, true),
        ] {
            d.cfg.set_text("theme", theme);
            d.cfg
                .set_text("accent", if light { "#ffffff" } else { "#000000" });
            let mut v = View::new(1280., 800., (-1., -1.), false);
            v.system_light = system_light;
            d.draw(&mut v);
            assert_eq!(v.light_surface(), light);
            assert_ne!(accent(&v), v.accent_text());
            v.hits.clear();
            v.collect_access = true;
            let bar = Rect::new(0., 0., 300., 44.);
            v.layer("bar:discord", bar);
            draw_pill(&voice, &mut v, bar, 12.);
            assert_eq!(
                v.labels["openDiscord"],
                "Discord voice · Lounge · Guest 2 left"
            );
            let panel = Rect::new(0., 50., 384., 263.);
            v.layer("panel:discord", panel);
            assert_eq!(draw_panel(&voice, &mut v, panel, 0., 0.), 0.);
            for layer in v.layers.iter().rev().take(2) {
                assert!(layer.items.iter().any(|i| matches!(&i.paint, Paint::Text { value, rgb, .. } if value == "Guest 2 left" && *rgb == accent(&v))));
                assert_eq!(
                    layer
                        .items
                        .iter()
                        .any(|i| matches!(&i.paint, Paint::Text { value, .. } if value == "0:00")),
                    layer.key == "panel:discord"
                );
                assert!(layer.items.iter().any(
                    |i| matches!(i.paint, Paint::Outline(_, color, _, _) if color == green(&v))
                ));
            }
            let controls: Vec<_> = v.hits.iter().map(|h| h.action.as_str()).collect();
            assert_eq!(
                controls,
                [
                    "close",
                    "discord:mute:1",
                    "discord:volume:1",
                    "discord:mic",
                    "discord:deafen",
                    "discord:leave",
                ]
            );
            assert_eq!(v.labels["discord:volume:1"], "Guest 1 volume");
            assert_eq!(v.labels["discord:mic"], "Mute microphone");
            for (index, hit) in v.hits.iter().enumerate() {
                assert_eq!(hit.rect, panel.intersection(hit.rect));
                for other in &v.hits[..index] {
                    let overlap = hit.rect.intersection(other.rect);
                    assert!(overlap.width <= 0. || overlap.height <= 0.);
                }
            }
        }
    }

    fn signed_in() -> Snapshot {
        let mut state = Snapshot::default();
        state.connected = true;
        let mut profile = glass_platform::discord::Profile::default();
        profile.user.name = "River".into();
        profile.user.id = "345678901234567890".into();
        profile.username = "river.stone".into();
        profile.tag = Some("DUSK".into());
        profile.public_flags = (1 << 9) | (1 << 7);
        state.profile = Some(profile.into());
        state
    }

    #[test]
    fn idle_pill_fits_the_wider_line_and_reserves_no_voice_space() {
        use glass_platform::discord::Presence;
        let mut s = signed_in();
        for (name, presence) in [
            ("Kai", Some(Presence::Busy)),
            ("Alexandra", Some(Presence::Away)),
            ("A", None),
            ("A long display name with spaces", Some(Presence::Online)),
        ] {
            std::sync::Arc::make_mut(s.profile.as_mut().unwrap())
                .user
                .name = name.into();
            s.presence = presence;
            for (height, inset) in [(28., 8.), (44., 20.), (60., 12.)] {
                let width = measured_width(&s, false, height, inset);
                let lane = width - 2. * inset - diameter(height) - 8.;
                let text = text_width(name, if height < 30. { 12. } else { 12.5 }, true)
                    .max(text_width(state_label(&s), 12., false));
                assert!(
                    (text.min(105.)..=text.ceil().min(105.) + 1.).contains(&lane),
                    "{name} at {height}: {lane} for {text} of text"
                );
                assert_eq!(width, measured_width(&s, true, height, inset));
            }
        }
        s.in_voice = true;
        s.members = members(8);
        assert_eq!(
            measured_width(&s, false, 44., 12.),
            24. + 24. + 8. + LABEL_WIDTH + 8. + pile_width(8, 24.)
        );
        assert_eq!(
            measured_width(&s, true, 44., 12.),
            24. + 29. + pile_width(8, 24.)
        );
    }

    #[test]
    fn profile_is_only_used_outside_voice_and_unavailable_presence_is_neutral() {
        use glass_platform::discord::Presence;
        let mut state = signed_in();
        for (status, label) in [
            (Some(Presence::Online), "Online"),
            (Some(Presence::Away), "Away"),
            (Some(Presence::Busy), "Busy"),
            (Some(Presence::Invisible), "Invisible"),
            (None, "Connected"),
        ] {
            state.presence = status;
            let voice = VoiceView {
                snapshot: &state,
                notice: "",
                app: Some(7),
            };
            let mut v = View::new(384., 450., (-1., -1.), false);
            v.collect_access = true;
            let width = measured_width(&state, false, 44., 12.);
            draw_pill(&voice, &mut v, Rect::new(0., 0., width, 44.), 12.);
            assert_eq!(
                v.labels["openDiscord"],
                format!("Discord · River · {label}")
            );
            let height = profile_height(idle_profile(&state).unwrap(), true);
            let panel = Rect::new(0., 50., 384., height);
            v.layer("panel:discord", panel);
            assert_eq!(draw_panel(&voice, &mut v, panel, 0., 0.), 0.);
            let hits: Vec<_> = v.hits.iter().map(|h| h.action.as_str()).collect();
            assert_eq!(hits, ["close", "launch:7"]);
            for text in ["River", "@river.stone", "DUSK", label, "Member since"] {
                assert!(
                    v.layers
                        .last()
                        .unwrap()
                        .items
                        .iter()
                        .any(|i| matches!(&i.paint, Paint::Text {value,..} if value == text))
                );
            }
        }
        state.in_voice = true;
        state.channel = "General".into();
        state.members = members(2);
        let voice = VoiceView {
            snapshot: &state,
            notice: "",
            app: Some(7),
        };
        let mut v = View::new(384., 300., (-1., -1.), false);
        draw_panel(&voice, &mut v, Rect::new(0., 0., 384., 263.), 0., 0.);
        assert!(v.hits.iter().any(|h| h.action == "discord:leave"));
        assert!(!v.hits.iter().any(|h| h.action == "launch:7"));
        state.in_voice = false;
        state.connected = false;
        assert!(idle_profile(&state).is_none());
    }

    #[test]
    #[ignore = "offscreen Discord profile with synthetic accounts and native type"]
    fn render_discord_profiles() {
        if crate::run_fixture_in_child("panels::discord::tests::render_discord_profiles") {
            return;
        }
        use glass_platform::discord::Presence;
        let mut d = Desktop::new();
        d.cfg = Default::default();
        let mut items = vec![];
        for (i, (theme, status)) in [
            ("Dark", Presence::Online),
            ("Light", Presence::Away),
            ("Metro", Presence::Busy),
        ]
        .into_iter()
        .enumerate()
        {
            let mut state = signed_in();
            state.presence = Some(status);
            let profile = std::sync::Arc::make_mut(state.profile.as_mut().unwrap());
            if i == 1 {
                profile.user.name = "A long display name with spaces".into();
                profile.accent = Some(0x198fae);
            }
            if i == 2 {
                profile.user.name = "Kai".into();
                profile.tag = None;
                profile.public_flags = 0;
                profile.user.avatar = Some(std::sync::Arc::from(
                    include_bytes!("../../assets/author.png").as_slice(),
                ));
            }
            let height = profile_height(profile, true);
            let voice = VoiceView {
                snapshot: &state,
                notice: "",
                app: Some(0),
            };
            d.cfg.set_text("theme", theme);
            let mut v = View::new(1280., 800., (-1., -1.), false);
            d.draw(&mut v);
            v.layer("fixture", Rect::new(0., 0., 1200., 430.));
            let x = i as f32 * 400.;
            let panel = Rect::new(x + 8., 8., 384., height);
            crate::bar::themes::material(&mut v, panel, theme, 22., 1., 0.);
            draw_panel(&voice, &mut v, panel, 0., 0.);
            let width = measured_width(&state, false, 44., 12.);
            let pill = Rect::new(x + (400. - width) * 0.5, 376., width, 44.);
            crate::bar::themes::material(&mut v, pill, theme, 22., 1., 0.);
            draw_pill(&voice, &mut v, pill, 12.);
            items.extend(v.layers.pop().unwrap().items);
        }
        let pixels = glass_platform::render_fixture(&items, 1200, 430).unwrap();
        assert_eq!(pixels.len(), 1200 * 430 * 4);
        if let Some(path) = std::env::var_os("GLASS_THEME_FIXTURES") {
            std::fs::write(
                std::path::Path::new(&path).join("discord-profile.bgra"),
                pixels,
            )
            .unwrap();
        }
    }

    #[test]
    fn waiting_for_desktop_does_not_request_new_consent() {
        let mut state = Snapshot::default();
        state.retrying = true;
        assert_eq!(state_label(&state), "Discord");
    }

    #[test]
    fn connect_cancel_and_launch_are_mutually_exclusive() {
        for (connected, connecting, expected) in [
            (false, false, "discord:connect"),
            (false, true, "discord:cancel"),
            (true, false, "launch:3"),
        ] {
            let mut state = Snapshot::default();
            state.connected = connected;
            state.connecting = connecting;
            let voice = VoiceView {
                snapshot: &state,
                notice: "",
                app: Some(3),
            };
            let mut v = View::new(384., 196., (-1., -1.), false);
            draw_panel(&voice, &mut v, Rect::new(0., 0., 384., 196.), 0., 0.);
            assert!(v.hits.iter().any(|h| h.action == expected));
            assert_eq!(v.hits.len(), 2);
            assert!(!v.hits.iter().any(|h| h.action == "discord:unlink"));
            assert!(!v.hits.iter().any(|h| h.action == "discord:mic"));
        }
    }

    #[test]
    fn voice_pill_limits_faces_and_shows_the_first_word_of_a_speakers_name() {
        let mut state = Snapshot::default();
        state.in_voice = true;
        state.members = members(12);
        state.members[11].name = "Ihavea Longname".into();
        state.members[11].speaking = true;
        let mut view = View::new(520., 44., (-1., -1.), false);
        let bar = Rect::new(0., 0., 520., 44.);
        view.layer("bar:discord", bar);
        let voice = VoiceView {
            snapshot: &state,
            notice: "",
            app: None,
        };
        draw_pill(&voice, &mut view, bar, 20.);
        let has = |label: &str| {
            view.layers[0]
                .items
                .iter()
                .any(|item| matches!(&item.paint, Paint::Text { value, .. } if value == label))
        };
        assert!(has("+7"), "the pill must cap portraits at five");
        assert!(has("Ihavea speaking"));
        assert_eq!(state.members[11].name, "Ihavea Longname");
    }

    #[test]
    fn five_portraits_and_one_overflow_circle_bound_the_width() {
        for size in [14., 19., 24.] {
            assert_eq!(pile_width(0, size), 0.);
            assert_eq!(pile_width(1, size), size);
            assert_eq!(pile_width(5, size), size * 5. - 20.);
            for count in [6, 12, 51, 128] {
                assert_eq!(pile_width(count, size), size * 6. - 20. + FACE_GAP);
            }
        }
        for base in [0xffffff, 0x121212] {
            for count in [5, 6, 128] {
                let mut view = View::new(210., 44., (-1., -1.), false);
                view.base = base;
                avatars(
                    &mut view,
                    Rect::new(0., 10., pile_width(count, 24.), 24.),
                    &members(count),
                );
                let draws = &view.layers[0].items;
                let badge = draws.iter().find(
                    |d| matches!(&d.paint, Paint::Text { value, .. } if value.starts_with('+')),
                );
                if count == 5 {
                    assert!(badge.is_none());
                    continue;
                }
                let badge = badge.unwrap();
                assert!(
                    matches!(&badge.paint, Paint::Text {value, center: true, ..} if value == &format!("+{}", count - 5))
                );
                assert_eq!(badge.rect.width, badge.rect.height);
                assert!(draws.iter().any(|d| d.rect == badge.rect
                    && matches!(d.paint, Paint::Fill(12., 0xd2d3d6 | 0x55565b, 1.))));
            }
        }
    }

    #[test]
    fn a_single_speaker_comes_forward_without_moving_the_stack() {
        let mut people = members(9);
        for (i, person) in people.iter_mut().enumerate() {
            person.avatar = Some(std::sync::Arc::from([i as u8]));
        }
        for speaker in [0, 2, 4, 8] {
            people[speaker].speaking = true;
            let mut view = View::new(200., 44., (-1., -1.), false);
            avatars(
                &mut view,
                Rect::new(0., 10., pile_width(9, 24.), 24.),
                &people,
            );
            let draws = &view.layers[0].items;
            let photos: Vec<_> = draws
                .iter()
                .filter_map(|d| match &d.paint {
                    Paint::Photo { pixels, .. } => Some((pixels[0] as usize, d.rect)),
                    _ => None,
                })
                .collect();
            assert_eq!(photos.len(), 5);
            assert_eq!(photos.last().unwrap().0, speaker);
            assert!(matches!(draws.last().unwrap().paint, Paint::Outline(..)));
            for (id, rect) in photos {
                assert_eq!(rect.x, id.min(4) as f32 * 19.);
                assert_eq!(rect.width, 24.);
            }
            people[speaker].speaking = false;
        }
    }

    #[test]
    fn speaking_never_moves_the_stack_or_replaces_the_first_four_people() {
        let mut people = members(8);
        for (i, person) in people.iter_mut().enumerate() {
            person.avatar = Some(std::sync::Arc::from([i as u8]));
        }
        for bits in 0u16..256 {
            for (i, person) in people.iter_mut().enumerate() {
                person.speaking = bits & (1 << i) != 0;
            }
            let mut view = View::new(210., 44., (-1., -1.), false);
            let selected = avatars(&mut view, Rect::new(50., 10., 130., 24.), &people);
            let expected = (5..8).chain(0..5).find(|&i| people[i].speaking);
            assert_eq!(
                selected.map(|m| m.id.as_str()),
                expected.map(|i| people[i].id.as_str())
            );
            let rings = view.layers[0]
                .items
                .iter()
                .filter(|draw| matches!(draw.paint, Paint::Outline(..)))
                .count();
            assert_eq!(rings, usize::from(expected.is_some()));
            let mut seen = [false; 5];
            let mut foreground = false;
            for draw in &view.layers[0].items {
                let Paint::Photo { pixels, .. } = &draw.paint else {
                    continue;
                };
                let id = pixels[0] as usize;
                let slot = id.min(4);
                assert!(!seen[slot], "two people in slot {slot} for {bits:b}");
                seen[slot] = true;
                assert_eq!(
                    draw.rect,
                    Rect::new(50. + 19. * slot as f32, 10., 24., 24.),
                    "position changed for {bits:b}"
                );
                if slot == 4 {
                    let expected = (5..8).find(|&i| people[i].speaking).unwrap_or(4);
                    assert_eq!(id, expected, "wrong overflow speaker for {bits:b}");
                }
                assert!(!foreground, "another photo covered the selected speaker");
                foreground = Some(id) == expected;
            }
            assert!(seen.into_iter().all(|present| present));
        }
    }

    #[test]
    fn one_caption_and_one_foreground_ring_follow_the_same_speaker() {
        for count in [2, 5, 55] {
            let mut people = members(count);
            people[0].name = "First Person".into();
            people[0].speaking = true;
            people[count - 1].name = "Other Person".into();
            people[count - 1].speaking = true;
            let mut view = View::new(210., 44., (-1., -1.), false);
            let selected = avatars(
                &mut view,
                Rect::new(0., 10., pile_width(count, 24.), 24.),
                &people,
            );
            let hidden = count > MAX_FACES;
            let caption = voice_label(count, selected, "", &view).0;
            assert_eq!(
                caption,
                if hidden {
                    "Other speaking"
                } else {
                    "First speaking"
                }
            );
            let draws = &view.layers[0].items;
            assert_eq!(
                draws
                    .iter()
                    .any(|d| matches!(&d.paint, Paint::Text{value,..} if value == "+50")),
                hidden
            );
            let rings: Vec<_> = draws
                .iter()
                .filter(|d| matches!(d.paint, Paint::Outline(..)))
                .collect();
            assert_eq!(rings.len(), 1);
            let ring = rings[0];
            let Paint::Outline(radius, ink, _, _) = ring.paint else {
                unreachable!()
            };
            assert_eq!(radius, ring.rect.width * 0.5);
            assert_eq!(ring.rect.width, ring.rect.height);
            assert_eq!(ink, green(&view));
            let center = if hidden { 88. } else { 12. };
            assert!((ring.rect.x + radius - center).abs() < 0.001);
        }
    }

    #[test]
    fn scrolling_displays_visible_rows_only_and_preserves_volume_target_ids() {
        let mut people = members(50);
        people[49].me = true;
        let mut view = View::new(384., 540., (-1., -1.), false);
        let area = Rect::new(10., 83., 364., ROW * 3.);
        assert_eq!(roster(&mut view, area, &people, 9999., 0.), ROW * 47.);
        assert_eq!(view.hits.len(), 4);
        assert_eq!(view.hits[1].action, "discord:volume:47");
        assert_eq!(view.hits[2].action, "discord:mute:48");
        assert_eq!(view.current_clip(), None);
    }

    #[test]
    fn voice_lines_share_speed_without_scrolling_the_activity_verb() {
        let mut state = Snapshot::default();
        state.in_voice = true;
        state.channel = "The channel with an unusually long name".into();
        state.members = members(1);
        let bar = Rect::new(0., 0., 222., 44.);
        for verb in ["joined", "left", "speaking"] {
            let notice = format!("A long display name that needs space {verb}");
            for motion in [true, false] {
                let voice = VoiceView {
                    snapshot: &state,
                    notice: &notice,
                    app: None,
                };
                let mut v = View::new(360., 240., (-1., -1.), motion);
                v.title_speed = Some(17.);
                v.layer("bar:discord", bar);
                let travel = draw_pill(&voice, &mut v, bar, 12.);
                let layer = &v.layers[0];
                assert!(
                    layer
                        .items
                        .iter()
                        .any(|i| matches!(&i.paint, Paint::Text { value, .. } if value == verb))
                );
                assert_eq!(travel > 0., motion);
                if motion {
                    assert_eq!(layer.titles.len(), 2);
                    assert!(layer.titles.iter().all(|line| line.speed == 17.));
                    let name = layer.titles.iter().find(|line| !line.bold).unwrap();
                    let channel = layer.titles.iter().find(|line| line.bold).unwrap();
                    assert!(name.crop.y >= channel.crop.y + channel.crop.height);
                    assert!(channel.crop.width > name.crop.width);
                    assert_eq!(channel.text, state.channel);
                    assert_eq!(name.text, "A long display name that needs space");
                } else {
                    assert!(layer.titles.is_empty());
                }
            }
        }
        let mut v = View::new(360., 240., (-1., -1.), true);
        v.title_speed = Some(24.);
        v.layer("bar:discord", bar);
        assert_eq!(caption(&mut v, bar, "Kai joined", 12., 0xffffff, true), 0.);
        assert!(v.layers[0].titles.is_empty());
    }

    #[test]
    fn join_and_leave_take_priority_over_speaking_and_keep_the_verb_visible() {
        let mut state = Snapshot::default();
        state.members = members(2);
        state.members[0].speaking = true;
        let mut view = View::new(384., 540., (-1., -1.), false);
        let speaker = state.members.first();
        assert_eq!(voice_label(2, speaker, "", &view).0, "Guest speaking");
        for verb in ["joined", "left"] {
            let label = format!("A very long participant name {verb}");
            let (shown, ink) = voice_label(2, speaker, &label, &view);
            assert_eq!(label, shown);
            caption(
                &mut view,
                Rect::new(0., 0., 82., 16.),
                &shown,
                12.,
                ink,
                true,
            );
            assert!(
                matches!(&view.layers[0].items.last().unwrap().paint,Paint::Text{value,..} if value==verb)
            );
        }
    }
}
