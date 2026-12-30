//! The Start overview uses the same app identifiers, hit regions, and cached
//! readings as the catalogue and desktop. It owns no timers or subscriptions.
use super::{DAYS, Date, Desktop, List, Rect, View, app_tile};

const HEAD: f32 = 30.;
const TILE: f32 = 78.;
const GAP: f32 = 8.;

pub(super) fn enabled(d: &Desktop) -> bool {
    d.cfg.enabled("startCards") && d.cfg.text("startSize") != "Compact" && d.size.0 >= 680.
}

pub(super) fn height(count: usize) -> f32 {
    570. + count.div_ceil(4).saturating_sub(2) as f32 * TILE
}

fn tile(v: &mut View, r: Rect, cmd: &str, label: &str) -> Rect {
    let hovered = v.over(r) && v.current_clip().is_none_or(|c| v.over(c));
    let glow = v.fade(cmd, hovered);
    let face = v.press_rect(r, cmd, 0.975);
    let radius = if v.light_surface() { 12. } else { 13. };
    v.rect(face, radius, v.ink, 0.055 + 0.07 * glow);
    v.outline(face.inset(0.5), radius, v.ink, 0.09 + glow * 0.08, 1.);
    if v.collect_access {
        v.labels.insert(cmd.into(), label.into());
    }
    v.button_hit(r, cmd, radius);
    face
}

fn today(d: &Desktop, v: &mut View, area: Rect) {
    let face = tile(v, area, "calendar", "Open calendar");
    let icon = face.at(13., 14., 48., 48.);
    v.rect(icon, 10., 0x1774df, 1.);
    v.rect(icon.at(5., 11., 38., 3.), 1.5, 0xffffff, 0.65);
    let Some(date) = Date::new(d.time.year, d.time.month, d.time.day) else {
        v.icon(icon, '\u{e787}', 26., 0xffffff);
        v.text(
            face.at(74., 0., face.width - 80., 76.),
            "Calendar",
            14.,
            v.ink,
            true,
        );
        return;
    };
    v.center(
        icon.at(0., 14., 48., 31.),
        date.day.to_string(),
        19.,
        0xffffff,
        true,
    );
    v.text(
        face.at(74., 10., face.width - 84., 18.),
        "Today",
        13.,
        v.ink,
        true,
    );
    v.text(
        face.at(74., 29., face.width - 84., 17.),
        format!(
            "{} {} {}",
            DAYS[date.weekday()],
            date.day,
            date.month_name()
        ),
        12.,
        v.ink,
        false,
    );
    let next = d
        .home
        .agenda()
        .get(&date.key())
        .and_then(|entries| entries.first())
        .map_or("No events today", String::as_str);
    v.text(
        face.at(74., 47., face.width - 84., 17.),
        next,
        12.,
        v.dim,
        false,
    );
}

fn status(d: &Desktop, v: &mut View, r: Rect) {
    let step = (r.width + GAP) * 0.25;
    let weather = tile(
        v,
        r.at(0., 0., step - GAP, r.height),
        "widget:weather",
        "Weather",
    );
    v.icon(
        weather.at(0., 6., weather.width, 30.),
        '\u{e753}',
        24.,
        v.accent_text(),
    );
    v.center(
        weather.at(0., 36., weather.width, 20.),
        crate::insights::weather_label(d),
        12.,
        v.ink,
        true,
    );
    let media = tile(
        v,
        r.at(step, 0., step - GAP, r.height),
        "player",
        "Now playing",
    );
    if let Some(track) = &d.track
        && let Some(art) = &track.artwork
    {
        v.photo(media.inset(2.), art.clone(), 10., 1., 0.5);
    } else {
        v.icon(media, '\u{e768}', 24., v.ink);
    }
    let disk = tile(
        v,
        r.at(step * 2., 0., r.width - step * 2., r.height),
        "widget:disk",
        "Storage",
    );
    v.icon(disk.at(9., 6., 18., 20.), '\u{eda2}', 14., v.accent_text());
    v.text(
        disk.at(32., 6., disk.width - 38., 20.),
        "Storage",
        12.,
        v.ink,
        true,
    );
    if let Some((free, total)) = d
        .stats
        .disk
        .filter(|&(free, total)| total > 0 && free <= total)
    {
        let bar = disk.at(11., 31., disk.width - 22., 5.);
        v.rect(bar, 2.5, v.ink, 0.14);
        v.rect(
            bar.at(0., 0., bar.width * (1. - free as f32 / total as f32), 5.),
            2.5,
            v.accent_text(),
            1.,
        );
        v.center(
            disk.at(0., 39., disk.width, 19.),
            format!("{} GB free", free >> 30),
            11.5,
            v.dim,
            false,
        );
    } else {
        v.center(
            disk.at(0., 30., disk.width, 22.),
            "View drives",
            12.,
            v.dim,
            false,
        );
    }
}

fn photos(d: &Desktop, v: &mut View, r: Rect) {
    let mut covers = d.widgets.cover_images();
    let covers = [covers.next(), covers.next()];
    if covers[0].is_none() {
        let face = tile(v, r, "startPhotos", "Open Pictures");
        let icon = face.at((face.width - 74.) * 0.5, 14., 74., 74.);
        v.rect(icon, 20., v.accent, 0.16);
        v.icon(icon, '\u{eb9f}', 38., v.accent_text());
        v.center(
            face.at(0., 94., face.width, 24.),
            "Pictures",
            14.,
            v.ink,
            true,
        );
        return;
    }
    v.text(
        r.at(4., 0., r.width - 8., 21.),
        "In pictures",
        12.,
        v.ink,
        true,
    );
    let width = if covers[1].is_none() {
        r.width
    } else {
        (r.width - GAP) * 0.5
    };
    for (index, (image, title, action)) in covers.into_iter().flatten().enumerate() {
        let face = tile(
            v,
            r.at(index as f32 * (width + GAP), 25., width, r.height - 25.),
            &action,
            title,
        );
        v.photo(face, image.clone(), 12., 1., 0.5);
    }
}

fn shortcuts(d: &Desktop, v: &mut View, r: Rect) {
    let step = (r.width + GAP) * 0.25;
    for (i, (cmd, glyph, label)) in [
        ("explorer", '\u{e8b7}', "Files"),
        ("clips", '\u{e77f}', "Stash"),
    ]
    .into_iter()
    .enumerate()
    {
        let face = tile(
            v,
            r.at(i as f32 * step, 0., step - GAP, r.height),
            cmd,
            label,
        );
        v.icon(
            face.at(0., 10., face.width, 35.),
            glyph,
            25.,
            v.accent_text(),
        );
        v.center(face.at(0., 47., face.width, 18.), label, 11.5, v.ink, false);
    }
    let face = tile(
        v,
        r.at(2. * step, 0., r.width - 2. * step, r.height),
        "startTasks",
        "Open to-do list",
    );
    v.icon(face.at(9., 6., 18., 20.), '\u{e73e}', 14., v.accent_text());
    v.text(
        face.at(31., 6., face.width - 36., 20.),
        "To-do",
        12.,
        v.ink,
        true,
    );
    let mut tasks = d.home.pending_tasks();
    for i in 0..2 {
        let task = match tasks.next() {
            Some(text) => text,
            None if i == 0 => "Add a task",
            None => break,
        };
        v.text(
            face.at(11., 30. + 18. * i as f32, face.width - 20., 18.),
            task,
            11.5,
            v.dim,
            false,
        );
    }
}

fn activity(d: &Desktop, v: &mut View, r: Rect, list: &List) {
    let mut top = 0.;
    let mut draw = |title: &str, indices: &[usize]| {
        if indices.is_empty() {
            return;
        }
        v.text(r.at(8., top, r.width - 12., 24.), title, 13., v.ink, true);
        top += HEAD;
        for &index in indices {
            let name = &d.apps[index];
            let cmd = format!("launch:{index}");
            let row = r.at(0., top, r.width, 58.);
            let face = v.button_face(row, &cmd, false);
            v.app_icon(face.at(8., 8., 42., 42.), -(index as isize) - 1, name);
            v.text(
                face.at(61., 0., face.width - 69., face.height),
                name,
                14.,
                v.ink,
                false,
            );
            v.button_hit(row, cmd, 10.);
            top += 60.;
        }
    };
    draw("Recently used", &list.recent);
    if list.all != 0 && list.recent.len() < 8 {
        let count = if list.recent.is_empty() {
            9
        } else {
            8 - list.recent.len()
        };
        let mut ids = [0; 9];
        let mut n = 0;
        for i in (0..list.all)
            .filter(|i| !list.recent.contains(i))
            .take(count)
        {
            ids[n] = i;
            n += 1;
        }
        draw("Apps", &ids[..n]);
    }
}

pub(super) fn draw(d: &Desktop, v: &mut View, body: Rect, list: &List) {
    let width = if list.all == 0 && list.recent.is_empty() {
        body.width
    } else {
        (body.width - 24.) * 0.49
    };
    let left = body.at(0., -d.scroll, width, height(list.pinned.len()));
    if d.cfg.text("theme") == "Metro" && width < body.width {
        let rail = body.at(
            width + 16.,
            -d.scroll,
            body.width - width - 16.,
            left.height,
        );
        v.rect(rail, 12., v.accent, 0.08);
        v.gradient(rail, 12., 0xffffff, 0.095, 0.);
    }
    let title = if list.pinned.is_empty() {
        "Today"
    } else {
        "Pinned apps"
    };
    v.text(left.at(4., 0., width - 84., 24.), title, 13., v.ink, true);
    if list.all != 0 {
        v.button(
            left.at(width - 69., 0., 69., 25.),
            "See all",
            "startAll",
            false,
        );
    }
    for (i, &index) in list.pinned.iter().enumerate() {
        let r = left.at(
            (i % 4) as f32 * width / 4.,
            HEAD + (i / 4) as f32 * TILE,
            width / 4.,
            TILE,
        );
        if r.y > body.y + body.height {
            break;
        }
        if r.y + TILE > body.y {
            app_tile(d, v, r, body, "Pinned", index);
        }
    }
    let y = HEAD + list.pinned.len().div_ceil(4) as f32 * TILE + GAP;
    today(d, v, left.at(0., y, width, 76.));
    status(d, v, left.at(0., y + 84., width, 64.));
    let pictures = 132. + (2usize.saturating_sub(list.pinned.len().div_ceil(4))) as f32 * TILE;
    photos(d, v, left.at(0., y + 156., width, pictures));
    shortcuts(d, v, left.at(0., y + 156. + pictures + GAP, width, 78.));
    if width < body.width {
        activity(
            d,
            v,
            body.at(
                width + 24.,
                -d.scroll,
                body.width - width - 24.,
                left.height,
            ),
            list,
        );
    }
}
