pub(crate) mod chatgpt;
pub(crate) mod discord;
pub(crate) mod gmail;
mod guide;
pub(crate) mod history;
pub mod home;
pub(crate) mod menu;
mod metrics;
pub(super) mod mixer;
mod overflow;
pub mod player;
pub(crate) mod preferences;
pub(crate) mod quick;
pub mod start;
pub(crate) mod switcher;
pub(crate) mod update_prompt;
mod walls;

use crate::desktop::Desktop;
use glass_ui::view::{Effect, Rect, View};

pub(crate) fn task_manager_button(v: &mut View, area: Rect) {
    v.tool(area, '\u{eea1}', "taskManager");
}

pub(crate) fn tools_rect(v: &View, top: bool) -> Rect {
    Rect::new(
        (v.width - 282.).max(6.),
        if top { v.height - 52. } else { 12. },
        270.,
        40.,
    )
}

pub fn tools(v: &mut View, top: bool, fullscreen: bool) {
    let r = tools_rect(v, top);
    v.layer("tools", r);
    v.glass(r, 20., 0.68, 0.65);
    v.button(r.at(6., 4., 90., 32.), "Preview", "guide", false);
    for (i, (glyph, action)) in [
        ('\u{E8A9}', "wd:edit"),
        ('\u{E7C4}', "switch"),
        ('\u{E713}', "settings:Bar"),
        (
            if fullscreen { '\u{E73F}' } else { '\u{E740}' },
            "fullscreen",
        ),
        ('\u{E738}', "toggle:showTools"),
    ]
    .into_iter()
    .enumerate()
    {
        v.tool(r.at(99. + i as f32 * 33., 4., 32., 32.), glyph, action)
    }
}

// Keep layout measurements in logical pixels until the final frame is placed.
pub(crate) struct PageSize {
    pub width: f32,
    pub height: f32,
    pub zoom: f32,
}

impl PageSize {
    pub fn fit(screen: (f32, f32), scale: i32, width: f32, margin: f32) -> Self {
        let available = (screen.0 - 16.).max(1.);
        let zoom = (scale as f32 / 100.).min((available / width).max(0.74));
        Self {
            width: width.min((available / zoom).floor().max(1.)),
            height: ((screen.1 - margin) / zoom).floor().max(160.),
            zoom,
        }
    }

    pub fn frame(&self, view: &View, height: f32) -> (f32, f32) {
        (
            (self.width * self.zoom)
                .ceil()
                .min((view.width - 16.).max(1.)),
            (height.min(self.height) * self.zoom)
                .ceil()
                .min((view.height - 16.).max(1.)),
        )
    }
}

fn page_size(d: &Desktop, nominal: f32, margin: f32) -> PageSize {
    PageSize::fit(d.size, d.cfg.display_scale(d.display), nominal, margin)
}

fn page_zoom(d: &Desktop, nominal: f32) -> f32 {
    page_size(d, nominal, 0.).zoom
}

fn page_width(d: &Desktop, nominal: f32) -> f32 {
    page_size(d, nominal, 0.).width
}

fn page_height(d: &Desktop, nominal: f32, margin: f32) -> f32 {
    page_size(d, nominal, margin).height
}

pub(crate) fn start_at_button(d: &Desktop) -> bool {
    d.panel == "start" && d.cfg.text("startPlace") == "Start button"
}

pub(crate) fn placement(d: &Desktop, v: &View) -> (Rect, Effect, f32) {
    let (width, height, owner): (f32, f32, Option<&str>) = match d.panel.as_str() {
        "start" => {
            let (w, h) = start::size(d, v.width);
            (w, h, Some("apps"))
        }
        "settings" => (880., 620., None),
        "chatgpt" => (chatgpt::SIZE.0, chatgpt::SIZE.1, Some("chatgpt")),
        "gmail" => (374., 190., Some("gmail")),
        "discord" => (384., discord::height(d), Some("discord")),
        "hardware" => (478., 566., Some("hardware")),
        "gaming" => (500., 576., None),
        "player" => (456., player::height(d), Some("pill")),
        "quick" | "quick:Edit" | "quick:Tray" | "quick:Mixer" | "quick:WiFi"
        | "quick:Bluetooth" | "quick:Sound" | "quick:Power" => {
            (384., quick::height(d), Some("status"))
        }
        "calendar" => (
            396.,
            d.home.calendar_height(&d.cfg, &d.time),
            Some("status"),
        ),
        "home" => (
            456.,
            d.home.height(&d.cfg, d.track.as_ref(), &d.time),
            Some("pill"),
        ),
        "switch" => {
            let (w, h) = switcher::size(d, v.width);
            (w, h, None)
        }
        "clips" => (760., 560., Some("pill")),
        "history" => (528., 546., Some("apps")),
        "shot" => (720., 492., None),
        "guide" => (544., 468., None),
        id if let Some(pill) = d.cfg.custom_pill(id) => (356., pill.height(), Some(id)),
        id => {
            let (w, h) = metrics::size(d);
            (w, h, id.strip_prefix("widget:"))
        }
    };
    let owner = match d.panel.as_str() {
        "start" if d.cfg.text("startPlace") == "Screen centre" => None,
        "switch" if d.cfg.enabled("switchAtBar") => Some("apps"),
        _ => d.panel_source.or(owner),
    };
    let anchor = owner.and_then(|k| d.panel_rect(k).or_else(|| d.panel_rect("apps")));
    let split = crate::bar::themes::split(d.cfg.text("theme"));
    let side = owner.is_some_and(|id| crate::bar::themes::on_side(&d.cfg, id));
    let at_button = start_at_button(d);
    let floating = split || side || at_button || d.panel == "switch" || d.cfg.enabled("floating");
    let start_button = if at_button {
        let action = if owner == Some("menubar") {
            "menuStart"
        } else {
            "start"
        };
        v.hits
            .iter()
            .find(|hit| {
                hit.action == action
                    && anchor.is_some_and(|r| {
                        r.contains(
                            hit.rect.x + hit.rect.width * 0.5,
                            hit.rect.y + hit.rect.height * 0.5,
                        )
                    })
            })
            .map(|hit| hit.rect)
    } else {
        None
    };
    let margin = match anchor {
        None => 90.,
        Some(_) if side => 36.,
        Some(a) if floating => 36. + a.height,
        Some(_) => 20.,
    };
    let page = page_size(d, width, margin);
    let zoom = page.zoom;
    let (width, height) = page.frame(v, height);
    let (x, y, effect) = if let Some(a) = anchor
        && side
    {
        let center = if let Some(button) = start_button {
            button.y + button.height * 0.5
        } else if owner == Some("apps") && d.cfg.text("theme") == "Linux" {
            a.y + a.height - height * 0.5
        } else if owner == Some("apps") {
            a.y + height * 0.5
        } else {
            a.y + a.height * 0.5
        };
        let popup = crate::bar::themes::beside(
            (v.width, v.height),
            a,
            center,
            Rect::new(0., 0., width, height),
        );
        (
            popup.x,
            popup.y,
            Effect::Popup {
                quick: d.panel == "start",
                pivot: 0.5,
            },
        )
    } else if let Some(a) = anchor {
        let above = if owner == Some("apps")
            || crate::bar::themes::frosted_header(d) && !matches!(owner, Some("status" | "menubar"))
        {
            d.cfg.text("position") == "Top"
        } else {
            d.top()
        };
        let x = if let Some(button) = start_button {
            button.x + (button.width - width) * 0.5
        } else if owner == Some("status") && !floating {
            a.x + a.width - width
        } else {
            a.x + (a.width - width) / 2.
        };
        let shift = if floating { a.height + 14. } else { 0. };
        let y = if above {
            a.y + shift
        } else {
            a.y + a.height - height - shift
        };
        let effect = if floating {
            Effect::Popup {
                quick: d.panel == "start",
                pivot: if above { 0. } else { 1. },
            }
        } else {
            Effect::Attached { anchor: a }
        };
        (x, y, effect)
    } else {
        (
            (v.width - width) / 2.,
            (v.height - height) / 2. - 10.,
            Effect::Popup {
                quick: matches!(d.panel.as_str(), "switch" | "start"),
                pivot: 0.5,
            },
        )
    };
    let x = x.round().clamp(8., (v.width - width - 8.).max(8.));
    // Keep the expanded panel flush with the owner even in a narrow desktop strip.
    let margin = if matches!(effect, Effect::Attached { .. }) {
        0.
    } else {
        8.
    };
    let y = y
        .round()
        .clamp(margin, (v.height - height - margin).max(margin));
    (Rect::new(x, y, width, height), effect, zoom)
}

pub fn draw(d: &mut Desktop, v: &mut View) {
    if d.panel == "overflow" {
        overflow::draw(d, v);
    } else if !d.panel.is_empty() {
        let (r, effect, zoom) = d.layout.take().unwrap_or_else(|| placement(d, v));
        d.panel_bounds = Some(r);
        d.panel_zoom = zoom;
        if d.panel == "switch" {
            switcher::surface(v, r, effect, d.overlay, &d.cfg, d.shadow());
        } else {
            v.layer(format!("panel:{}", d.panel), r);
            v.effect(effect);
            let minimum = if v.light_surface() {
                0.76_f32
            } else {
                0.77_f32
            };
            crate::bar::themes::material(
                v,
                r,
                d.cfg.text("theme"),
                match d.cfg.text("theme") {
                    "Mac" => 23.,
                    "Linux" => 16.,
                    "Drive" | "Clean" => 20.,
                    "Minimalist" => 6.,
                    "Modern" | "Metro" => 12.,
                    "Frosted" => 19.,
                    _ => 24.,
                },
                if d.cfg.afterglow() && d.cfg.number("tint") == 89 {
                    0.93
                } else {
                    minimum.max(d.cfg.number("tint") as f32 / 100.)
                },
                d.cfg.pane_shadow() as f32 / 100.,
            );
        }
        if let Some(model) = v.layers.last_mut() {
            model.revision = d.page_revision;
            if let Effect::Attached { anchor } = effect {
                model.radius = (d.cfg.number("radius") as f32 * anchor.height
                    / d.cfg.number("size") as f32)
                    .min(anchor.height.min(anchor.width) * 0.5);
            }
        }
        d.focus_base = v.hits.len();
        v.hit(r, "inside");
        v.page(r, zoom, |v, r| {
            let body = Rect {
                y: r.y - d.scroll,
                ..r
            };
            v.clip(Some(r));
            d.max_scroll = 0.;
            match d.panel.as_str() {
                "settings" => preferences::draw(d, v, r),
                "gmail" => gmail::panel(d, v, r),
                "discord" => d.max_scroll = discord::panel(d, v, r),
                "chatgpt" => {
                    d.max_scroll = d.chatgpt.draw(v, r, d.scroll, d.apps.position("ChatGPT"));
                }
                "hardware" => {
                    d.max_scroll = d
                        .monitor
                        .draw(v, r, d.scroll, d.cfg.enabled("island:hardware"))
                }
                "gaming" => d.max_scroll = d.gaming.draw(v, r, d.scroll, &d.cfg, d.game_active),
                "player" => player::draw(d, v, r),
                "quick:Mixer" => mixer::draw(d, v, r),
                "switch" => switcher::draw(d, v, r),
                "start" => start::draw(d, v, r),
                "quick" | "quick:Edit" | "quick:Tray" | "quick:WiFi" | "quick:Bluetooth"
                | "quick:Sound" | "quick:Power" => quick::draw(d, v, r),
                "guide" => guide::draw(d, v, r),
                "calendar" => {
                    d.max_scroll =
                        (d.home.calendar_panel(v, body, &d.cfg, &d.time) - r.height).max(0.);
                }
                "home" => {
                    let mut body = body;
                    if d.pending_focus
                        .as_ref()
                        .is_some_and(|k| k.starts_with("home:event:"))
                    {
                        let height = d.home.height(&d.cfg, d.track.as_ref(), &d.time);
                        d.scroll = (height - r.height).max(0.);
                        body.y = r.y - d.scroll;
                    }
                    let volume = d
                        .track
                        .as_ref()
                        .filter(|t| t.volume_only())
                        .and_then(|_| d.player_volume());
                    d.max_scroll = (d
                        .home
                        .draw(v, body, &d.cfg, d.track.as_ref(), volume, &d.time)
                        - r.height)
                        .max(0.)
                }
                "clips" => d.max_scroll = (d.home.stash(v, body) - r.height).max(0.),
                "history" => {
                    if let Some(history) = &d.clip_history {
                        d.max_scroll = history.draw(v, r, d.scroll);
                    }
                }
                "shot" => d.home.sketch(v, r),
                id if let Some(pill) = d.cfg.custom_pill(id) => d.max_scroll = pill.panel(d, v, r),
                _ => metrics::draw(d, v, r),
            }
            v.clip(None);
        });
        d.scroll = d.scroll.clamp(0., d.max_scroll);
    }
    if d.menu.is_some() {
        d.focus_base = 0;
        v.hits.clear();
        v.accessible.clear();
        v.previews.clear();
        menu::draw(d, v)
    } else if d.panel.is_empty() && (d.volume || d.pin_volume || d.volume_focused()) {
        if let Some(speaker) = v.hits.iter().position(|h| h.action == "speaker") {
            let before = v.hits.len();
            player_volume(d, v.hits[speaker].rect, v);
            let controls = v.hits.len() - before;
            // Tab from the speaker reaches its slider before other bar groups.
            v.hits[speaker + 1..].rotate_right(controls);
        } else {
            d.volume = false;
            d.pin_volume = false;
        }
    } else if d.panel.is_empty() {
        switcher::tooltip(d, v)
    }
}

fn player_volume(d: &Desktop, speaker: Rect, v: &mut View) {
    let Some(pill) = d.panel_rect("pill") else {
        return;
    };
    let zoom = page_zoom(d, 51.).min(((v.height - pill.height - 32.) / 201.).max(0.1));
    let (width, height) = (51. * zoom, 201. * zoom);
    let r = Rect::new(
        (speaker.x + (speaker.width - width) * 0.5).clamp(7., (v.width - width - 7.).max(7.)),
        if d.top() {
            pill.y + pill.height + 10.
        } else {
            pill.y - height - 10.
        },
        width,
        height,
    );
    let side = crate::bar::themes::on_side(&d.cfg, "pill");
    let r = if side {
        crate::bar::themes::beside(
            (v.width, v.height),
            pill,
            speaker.y + speaker.height * 0.5,
            r,
        )
    } else {
        r
    };
    v.layer("volume-popup", r);
    v.effect(Effect::Companion {
        pivot: if d.top() { 0. } else { 1. },
    });
    v.glass(r, 22. * zoom, 0.96, d.shadow());
    // The bar and slider must share a continuous pointer path.
    let bridge = if d.top() { r.y - 10. } else { r.y };
    let hit = if side {
        Rect::new(
            if r.x > pill.x { r.x - 11. } else { r.x },
            r.y,
            r.width + 11.,
            r.height,
        )
    } else {
        Rect::new(r.x, bridge, r.width, r.height + 10.)
    };
    v.hit(hit, "volumeInside");
    v.page(r, zoom, |v, r| draw_volume(d, v, r));
}

fn draw_volume(d: &Desktop, v: &mut View, r: Rect) {
    let Some(volume) = d.player_volume() else {
        v.center(r.at(0., 77., r.width, 20.), "No app", 11., v.dim, false);
        v.center(r.at(0., 99., r.width, 20.), "audio", 11., v.dim, false);
        return;
    };
    v.center(
        r.at(0., 7., 51., 24.),
        format!("{}%", volume.percent),
        12.,
        v.ink,
        false,
    );
    let level = mixer::Level::from(volume);
    let y = 118. * (1. - level.fraction);
    v.rect(r.at(23., 38., 5., 118.), 2.5, v.ink, 0.2);
    v.rect(
        r.at(23., 38. + y, 5., 118. - y),
        2.5,
        v.accent,
        level.opacity,
    );
    v.rect(r.at(18., 31. + y, 15., 15.), 7.5, v.ink, 1.);
    v.hit(r.at(4., 38., 43., 118.), "playerVolume");
    v.tool(r.at(9., 163., 33., 30.), level.glyph, "playerMute");
}

#[cfg(test)]
mod sizing_tests {
    use super::*;

    #[test]
    fn zoom_fits_gallery_settings_and_other_panels_at_the_same_insets() {
        let v = View::new(390., 520., (-1., -1.), false);
        for nominal in [370., 384., 512., 520., 580., 620., 880.] {
            let fitted = PageSize::fit((v.width, v.height), 130, nominal, 90.);
            let (w, h) = fitted.frame(&v, 620.);
            assert!(w <= 374. && h <= 430.);
            assert!(fitted.zoom >= 0.74);
        }
        let normal = PageSize::fit((1920., 1080.), 100, 370., 80.);
        assert_eq!((normal.width, normal.zoom), (370., 1.));
    }
}
