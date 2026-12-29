//! Inbox status without message previews or account identifiers.
use super::Desktop;
use glass_ui::view::{Rect, View, wrap};
use std::sync::{Arc, LazyLock};

pub(crate) fn logo(v: &mut View, disc: Rect, inset: f32) {
    // Google's original Gmail product icon. Both surfaces share one image cache key.
    static MARK: LazyLock<Arc<[u8]>> =
        LazyLock::new(|| Arc::from(&include_bytes!("../../assets/gmail.png")[..]));
    let radius = disc.width * 0.5;
    v.rect(disc, radius, 0xffffff, 1.);
    if v.light_surface() {
        v.outline(disc.inset(0.5), radius - 0.5, 0, 0.12, 1.);
    }
    v.photo(disc.inset(inset), Arc::clone(&MARK), 0., 1., 0.5);
}

fn count(n: u32) -> String {
    match n {
        0 => "Inbox clear".into(),
        1 => "1 unread email".into(),
        _ => format!("{n} unread emails"),
    }
}

pub fn pill(d: &Desktop, v: &mut View, r: Rect, inset: f32) {
    let label = match d.gmail.unread() {
        Some(n) if n > 9999 => "9999+".into(),
        Some(n) => n.to_string(),
        None if d.gmail.busy() => "…".into(),
        None if d.cfg.enabled("gmailLink") => "—".into(),
        None => "Gmail".into(),
    };
    let disc = if r.width < 72. {
        let disc = r.at((r.width - 24.) * 0.5, 9., 24., 24.);
        logo(v, disc, 4.);
        v.center(r.at(4., 36., r.width - 8., 16.), label, 11., v.ink, true);
        disc
    } else {
        draw_pill(v, r, inset, label)
    };
    let unseen = d.gmail.unseen();
    if unseen {
        let badge = disc.at(disc.width - 9., -2., 12., 12.);
        v.rect(badge, 6., v.base, 1.);
        v.rect(badge.inset(2.), 4., v.accent_text(), 1.);
    }
    if v.collect_access {
        let text = d
            .gmail
            .unread()
            .map(count)
            .unwrap_or_else(|| "Inbox count unavailable".into());
        let state = if unseen { " · New mail" } else { "" };
        v.labels
            .insert("openGmail".into(), format!("Gmail · {text}{state}"));
    }
}

pub(crate) fn draw_pill(v: &mut View, r: Rect, inset: f32, label: impl Into<String>) -> Rect {
    let disc = r.at(inset, (r.height - 26.) * 0.5, 26., 26.);
    logo(v, disc, 4.);
    v.center(
        r.at(inset + 30., 0., 42., r.height),
        label,
        13.,
        v.ink,
        true,
    );
    disc
}

pub fn panel(d: &Desktop, v: &mut View, r: Rect) {
    let refresh = (d.gmail.connected() || d.gmail.remembered()) && !d.gmail.busy();
    draw_panel(v, r, d.gmail.unread(), d.gmail.message(), refresh);
}

pub(crate) fn draw_panel(v: &mut View, r: Rect, unread: Option<u32>, message: &str, refresh: bool) {
    let body = r.inset(16.);
    let w = body.width;
    logo(v, body.at(0., 1., 30., 30.), 5.);
    v.text(body.at(39., 0., w - 79., 32.), "Gmail", 19., v.ink, true);
    v.tool(body.at(w - 32., 0., 32., 32.), '\u{e711}', "close");
    if v.collect_access {
        v.labels.insert("close".into(), "Close Gmail".into());
    }
    let label = unread.map(count).unwrap_or_else(|| "Inbox".into());
    v.text(body.at(0., 39., w, 30.), label, 19., v.ink, true);
    let message = match message {
        "" => "Connect Gmail in Accounts to see the unread count.",
        value => value,
    };
    for (i, line) in wrap(message, w, 13.).into_iter().take(2).enumerate() {
        v.text(
            body.at(0., 71. + i as f32 * 18., w, 18.),
            line,
            13.,
            v.dim,
            false,
        );
    }
    let width = if refresh {
        (w - 12.) / 3.
    } else {
        (w - 6.) / 2.
    };
    let button = |i: f32| body.at(i * (width + 6.), body.height - 34., width, 34.);
    v.button(button(0.), "Open Gmail", "gmail:inbox", true);
    v.button(button(1.), "Accounts", "settings:Accounts", false);
    if refresh {
        v.button(button(2.), "Refresh", "gmail:refresh", false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::Paint;

    #[test]
    fn pill_and_panel_share_the_full_colour_mark_and_leave_the_count_clear() {
        let mut view = View::new(800., 450., (-1., -1.), false);
        let panel = Rect::new(0., 0., 374., 190.);
        view.layer("panel:gmail", panel);
        draw_panel(&mut view, panel, Some(12), "Connected to Gmail.", true);
        let Paint::Photo { pixels, .. } = &view.layers[0].items[1].paint else {
            panic!("Gmail header has no logo")
        };
        let mark = Arc::clone(pixels);
        assert!(mark.starts_with(b"\x89PNG\r\n\x1a\n"));
        for (scale, height, inset, label) in [
            (1., 32., 2., "9999+"),
            (1.25, 44., 13., "12"),
            (2., 72., 32., "Gmail"),
        ] {
            let r = Rect::new(16., 8., (72. + 2. * inset) * scale, height * scale);
            view.layer("bar:gmail", r);
            view.page(r, scale, |v, r| {
                draw_pill(v, r, inset, label);
            });
            let items = &view.layers.last().unwrap().items;
            let disc = items[0].rect;
            assert!(
                matches!(items[0].paint, Paint::Fill(rad, 0xffffff, 1.) if rad * 2. == disc.width)
            );
            assert_eq!(disc.height, disc.width);
            assert_eq!(2. * disc.y + disc.height, r.height);
            assert!(
                matches!(&items[1].paint, Paint::Photo { pixels, .. } if Arc::ptr_eq(pixels, &mark))
            );
            assert!(matches!(&items[2].paint, Paint::Text { value, .. } if value == label));
            assert!(disc.x + disc.width < items[2].rect.x);
            assert_eq!(
                items[2].rect.x + items[2].rect.width,
                r.width - inset * scale
            );
        }
    }
}
