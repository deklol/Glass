//! A nonmodal update offer next to this display's notification controls.
use super::{Desktop, Effect, Rect, View};
use crate::bar::themes;
use glass_platform::updates::Status;

const WIDTH: f32 = 376.;
const HEIGHT: f32 = 152.;
const GAP: f32 = 10.;

// Keep clear of both the menu and the dock, including two rows on the same edge.
fn placement(d: &Desktop, v: &View) -> Option<(Rect, f32, f32)> {
    let (mut left, mut top, mut right, mut bottom) = (0_f32, 0_f32, v.width, v.height);
    let vertical = matches!(d.cfg.display_position(d.display), "Left" | "Right");
    let split = themes::split(d.cfg.display_theme(d.display));
    let side = |id: &str| vertical && !(split && themes::upper(false, id));
    for (id, r) in &d.bar {
        if side(id) {
            if r.x + r.width * 0.5 < v.width * 0.5 {
                left = left.max(r.x + r.width);
            } else {
                right = right.min(r.x);
            }
        } else if r.y + r.height * 0.5 < v.height * 0.5 {
            top = top.max(r.y + r.height);
        } else {
            bottom = bottom.min(r.y);
        }
    }
    let free = Rect::new(left, top, right - left, bottom - top).inset(GAP);
    let zoom = (d.cfg.display_scale(d.display) as f32 / 100.)
        .min(free.width / WIDTH)
        .min(free.height / HEIGHT);
    if zoom <= 0. {
        return None;
    }
    let (w, h) = (
        (WIDTH * zoom).ceil().min(free.width),
        (HEIGHT * zoom).ceil().min(free.height),
    );
    let anchor = v
        .hits
        .iter()
        .rev()
        .find(|h| h.action == "notificationCentre")
        .map(|h| h.rect)
        .or_else(|| d.panel_rect("status"));
    let (x, y, pivot) = if let Some(a) = anchor {
        let cx = a.x + a.width * 0.5;
        let cy = a.y + a.height * 0.5;
        if side("status") {
            (
                if cx < v.width * 0.5 { left } else { right },
                cy - h * 0.5,
                0.5,
            )
        } else if cy < v.height * 0.5 {
            (cx - w * 0.5, top, 0.)
        } else {
            (cx - w * 0.5, bottom, 1.)
        }
    } else if d.top() {
        (right, top, 0.)
    } else {
        (right, bottom, 1.)
    };
    let x = x.round().clamp(free.x, free.x + (free.width - w).max(0.));
    let y = y.round().clamp(free.y, free.y + (free.height - h).max(0.));
    Some((Rect::new(x, y, w, h), zoom, pivot))
}

pub(crate) fn draw(d: &Desktop, v: &mut View, status: Status) {
    let (version, title, action) = match status {
        Status::Available(version) => (
            version,
            "Glass update available",
            "Install and restart Glass",
        ),
        Status::Staged(version) => (version, "Glass update ready", "Install and restart Glass"),
        Status::ReviewRequired(version) => (version, "Review Glass update", "Review in Setup"),
        _ => return,
    };
    let Some((r, zoom, pivot)) = placement(d, v) else {
        return;
    };
    v.layer("panel:updatePrompt", r);
    v.effect(Effect::Popup {
        quick: false,
        pivot,
    });
    themes::material(
        v,
        r,
        d.cfg.display_theme(d.display),
        20. * zoom,
        (d.cfg.number("tint") as f32 / 100.).max(0.85),
        d.cfg.pane_shadow() as f32 / 100.,
    );
    v.hit(r, "inside");
    v.page(r, zoom, |v, r| {
        let body = r.inset(16.);
        let mark = body.at(0., 0., 42., 42.);
        v.rect(mark, 13., v.accent, 0.18);
        v.glass_mark(mark.inset(9.));
        let width = body.width - 94.;
        v.text(body.at(54., -1., width, 24.), title, 17., v.ink, true);
        v.text(
            body.at(54., 23., width, 19.),
            format!("Version {version}"),
            13.,
            v.dim,
            false,
        );
        v.tool(
            body.at(body.width - 32., 0., 32., 32.),
            '\u{e711}',
            "dismissUpdate",
        );
        v.text(
            body.at(0., 51., body.width, 20.),
            "Do not disturb mutes update alerts until you turn them on.",
            12.,
            v.dim,
            false,
        );
        v.button(
            body.at(0., 82., 132., 38.),
            "Do not disturb",
            "muteUpdates",
            false,
        );
        v.button(
            body.at(142., 82., body.width - 142., 38.),
            action,
            format!("installNotice:{version}"),
            true,
        );
        if v.collect_access {
            v.labels
                .insert("dismissUpdate".into(), "Dismiss update for now".into());
            v.labels.insert(
                "muteUpdates".into(),
                "Mute update alerts until re-enabled in About".into(),
            );
            v.labels.insert(
                format!("installNotice:{version}"),
                format!("{action}, version {version}"),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_platform::updates::Version;
    use glass_ui::view::Application;

    #[test]
    #[ignore = "synthetic theme render of desktop update alerts"]
    fn render_update_prompts() {
        if crate::run_fixture_in_child("panels::update_prompt::tests::render_update_prompts") {
            return;
        }
        let mut d = Desktop::new();
        d.cfg = Default::default();
        let version = glass_platform::updates::Version::parse("2.1.7").unwrap();
        let mut items = Vec::new();
        for (i, (theme, status)) in [
            ("Dark", Status::Available(version)),
            ("Light", Status::Staged(version)),
            ("Metro", Status::ReviewRequired(version)),
        ]
        .into_iter()
        .enumerate()
        {
            d.cfg.set_text("theme", theme);
            let mut view = View::new(1280., 800., (-1., -1.), false);
            d.draw(&mut view);
            draw(&d, &mut view, status);
            let layer = view.layers.pop().unwrap();
            assert_eq!(layer.key, "panel:updatePrompt");
            let offset = 6. + 390. * i as f32;
            for mut item in layer.items {
                item.rect.x += offset;
                if let Some(clip) = &mut item.clip {
                    clip.x += offset;
                }
                items.push(item);
            }
        }
        let pixels = glass_platform::render_fixture(&items, 1170, 160).unwrap();
        assert_eq!(pixels.len(), 1170 * 160 * 4);
        if let Some(path) = std::env::var_os("GLASS_THEME_FIXTURES") {
            std::fs::write(
                std::path::Path::new(&path).join("update-prompts.bgra"),
                pixels,
            )
            .unwrap();
        }
    }

    #[test]
    fn update_notice_requires_an_actionable_version_and_handles_missing_anchors() {
        let d = Desktop::new();
        let mut v = View::new(340., 410., (-1., -1.), false);
        let version = Version::parse("65535.65535.65535").unwrap();
        for state in [
            Status::Ready,
            Status::Current,
            Status::Applied(version),
            Status::Error("unavailable"),
        ] {
            draw(&d, &mut v, state);
            assert!(v.layers.is_empty() && v.hits.is_empty());
        }
        v.collect_access = true;
        draw(&d, &mut v, Status::ReviewRequired(version));
        let key = format!("installNotice:{version}");
        assert!(v.labels[&key].starts_with("Review in Setup"));
        assert!(
            v.hits
                .iter()
                .all(|hit| hit.rect.x >= 0. && hit.rect.x + hit.rect.width <= v.width)
        );
    }

    #[test]
    #[ignore = "offscreen theme layouts with synthetic update availability"]
    fn trial_update_notice_clears_each_bar_and_has_separate_actions() {
        let version = Version::parse("2.1.7").unwrap();
        let mut d = Desktop::new();
        d.overlay = true;
        for theme in [
            "Dark",
            "Light",
            "System",
            "Afterglow",
            "Linux",
            "Mac",
            "Minimalist",
            "Drive",
            "Clean",
            "Modern",
            "Frosted",
            "Metro",
        ] {
            d.cfg.set_text("theme", theme);
            for edge in ["Left", "Right", "Top", "Bottom"] {
                d.cfg.set_text("position", edge);
                let mut v = View::new(1366., 768., (-1., -1.), false);
                d.draw(&mut v);
                let first = v.hits.len();
                draw(&d, &mut v, Status::Available(version));
                let layer = v.layers.last().unwrap();
                assert!(matches!(layer.effect, Effect::Popup { .. }));
                let r = layer.bounds;
                for (id, bar) in &d.bar {
                    let overlap = r.intersection(*bar);
                    assert!(
                        overlap.width <= 0. || overlap.height <= 0.,
                        "{theme} {edge} {id}"
                    );
                }
                let hits = &v.hits[first..];
                assert_eq!(
                    hits.iter().map(|h| h.action.as_str()).collect::<Vec<_>>(),
                    [
                        "inside",
                        "dismissUpdate",
                        "muteUpdates",
                        "installNotice:2.1.7"
                    ]
                );
                for (i, hit) in hits.iter().enumerate().skip(1) {
                    let b = hit.rect;
                    assert!(b.width > 0. && b.height > 0.);
                    assert!(b.x >= r.x && b.y >= r.y);
                    assert!(b.x + b.width <= r.x + r.width && b.y + b.height <= r.y + r.height);
                    for other in &hits[1..i] {
                        let overlap = hit.rect.intersection(other.rect);
                        assert!(overlap.width <= 0. || overlap.height <= 0.);
                    }
                }
            }
        }
    }
}
