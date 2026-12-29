//! One count from the inbox label. No message previews or account identifiers.
use super::Desktop;
use glass_ui::view::{Rect, View, wrap};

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
    v.icon(r.at(inset, 0., 22., r.height), '\u{e715}', 17., v.ink);
    v.center(
        r.at(inset + 23., 0., 49., r.height),
        label,
        13.,
        v.ink,
        true,
    );
    if v.collect_access {
        let text = d
            .gmail
            .unread()
            .map(count)
            .unwrap_or_else(|| "Inbox count unavailable".into());
        v.labels
            .insert("openGmail".into(), format!("Gmail · {text}"));
    }
}

pub fn panel(d: &Desktop, v: &mut View, r: Rect) {
    let body = r.inset(16.);
    let w = body.width;
    v.icon(body.at(0., 0., 24., 32.), '\u{e715}', 19., v.accent_text());
    v.text(body.at(32., 0., w - 72., 32.), "Gmail", 19., v.ink, true);
    v.tool(body.at(w - 32., 0., 32., 32.), '\u{e711}', "close");
    if v.collect_access {
        v.labels.insert("close".into(), "Close Gmail".into());
    }
    let label = d
        .gmail
        .unread()
        .map(count)
        .unwrap_or_else(|| "Inbox".into());
    v.text(body.at(0., 39., w, 30.), label, 19., v.ink, true);
    let message = match d.gmail.message() {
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
    let refresh = (d.gmail.connected() || d.gmail.remembered()) && !d.gmail.busy();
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
