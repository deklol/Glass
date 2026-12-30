use super::Desktop;
use glass_platform::sources::{MixerRow, Volume};
use glass_ui::view::{Rect, View};
use std::time::{Duration, Instant};

const EXAMPLES: [&str; 4] = ["Firefox", "Spotify", "Discord", "ChatGPT"];
const INSET: f32 = 18.;
const ROW: f32 = 69.;
const LIST_TOP: f32 = 151.;

// Never retain an array index, native process handle or PID across a redraw.
pub(crate) struct ClosePrompt {
    pub id: u64,
    name: String,
    expires: Instant,
}

impl ClosePrompt {
    pub fn new(rows: &[MixerRow], id: u64) -> Option<Self> {
        let row = rows.iter().find(|app| app.id == id && app.can_close)?;
        Some(Self {
            id,
            name: row.name.clone(),
            expires: Instant::now() + Duration::from_secs(12),
        })
    }

    pub fn valid(&self, rows: &[MixerRow]) -> bool {
        Instant::now() < self.expires
            && rows
                .iter()
                .any(|app| app.id == self.id && app.can_close && app.name == self.name)
    }
}

/// Saved preview levels never contain Windows session identifiers.
pub(crate) struct ExampleMix([MixerRow; EXAMPLES.len()]);

impl ExampleMix {
    pub(crate) fn restore(saved: Option<&serde_json::Value>) -> Self {
        Self(std::array::from_fn(|index| {
            let name = EXAMPLES[index];
            let level = saved
                .and_then(|v| v["trayVolume"][name].as_u64())
                .filter(|v| *v <= 100)
                .unwrap_or(60);
            MixerRow {
                id: index as u64,
                name: name.into(),
                icon: None,
                can_close: false,
                volume: Volume {
                    percent: level as u8,
                    muted: false,
                },
            }
        }))
    }

    pub(crate) fn save(&self) -> serde_json::Value {
        self.0
            .iter()
            .map(|row| {
                (
                    row.name.clone(),
                    serde_json::Value::from(row.volume.percent),
                )
            })
            .collect()
    }

    pub(crate) fn row(&self, index: usize) -> Option<&MixerRow> {
        self.0.get(index)
    }

    pub(crate) fn adjust(&mut self, index: usize, level: Option<f32>) -> bool {
        let Some(row) = self.0.get_mut(index) else {
            return false;
        };
        if let Some(percent) = level {
            if !percent.is_finite() {
                return false;
            }
            row.volume.percent = percent.round().clamp(0., 100.) as u8;
            row.volume.muted = false;
        } else {
            row.volume.muted ^= true;
        }
        true
    }
}

pub(super) fn height(rows: Option<&[MixerRow]>) -> f32 {
    let count = rows.map_or(0, <[MixerRow]>::len).clamp(1, 6);
    2. * INSET + LIST_TOP + ROW * count as f32
}

pub(crate) fn list_height(panel_height: f32) -> f32 {
    (panel_height - 2. * INSET - LIST_TOP).max(1.)
}

pub(super) fn draw(d: &mut Desktop, v: &mut View, r: Rect) {
    let body = r.inset(INSET);
    let preview = !d.overlay && d.devices.preview;
    let w = body.width;
    v.tool(body.at(0., 0., 32., 32.), '\u{e72b}', "quick");
    v.text(
        body.at(42., 0., w - 84., 32.),
        "Volume mixer",
        19.,
        v.ink,
        true,
    );
    v.tool(body.at(w - 32., 0., 32., 32.), '\u{e711}', "close");

    let master = body.at(0., 45., w, 68.);
    v.rect(master, 14., v.ink, 0.055);
    v.text(
        master.at(12., 3., w - 24., 25.),
        if preview {
            "Example volume"
        } else {
            "System volume"
        },
        13.,
        v.ink,
        true,
    );
    let volume = if preview {
        d.devices.volume()
    } else {
        d.media.system_volume()
    };
    if let Some(volume) = volume {
        let (mute, level) = if preview {
            ("device:mute", "exampleLevel")
        } else {
            ("mute", "master")
        };
        slider(v, master.at(6., 29., w - 12., 32.), volume, mute, level);
    } else {
        v.text(
            master.at(12., 30., w - 24., 26.),
            "No output available",
            12.,
            v.dim,
            false,
        );
    }

    let area = body.at(0., LIST_TOP, w, list_height(r.height));
    v.text(
        body.at(3., 118., w - 6., 30.),
        if preview {
            "Examples · Windows audio is unchanged"
        } else {
            "Apps on the default output"
        },
        13.,
        v.dim,
        true,
    );
    d.max_scroll = if preview {
        d.mixer_close = None;
        draw_rows(v, area, Some(&d.example_mix.0), d.scroll, true, None)
    } else {
        let rows = d.media.mixer_rows();
        let rows = rows.as_deref();
        d.mixer_close
            .take_if(|prompt| !prompt.valid(rows.unwrap_or_default()));
        let pending = d.mixer_close.as_ref().map(|prompt| prompt.id);
        draw_rows(v, area, rows, d.scroll, false, pending)
    };
    v.clip(Some(r));
}

/// Keep the output glyph and track intensity independent of the slider orientation.
pub(crate) struct Level {
    pub fraction: f32,
    pub glyph: char,
    pub opacity: f32,
}

impl Level {
    pub fn new(fraction: f32, muted: bool) -> Self {
        Self {
            fraction: fraction.clamp(0., 1.),
            glyph: if muted || fraction <= 0. {
                '\u{e74f}'
            } else {
                '\u{e767}'
            },
            opacity: if muted { 0.45 } else { 1. },
        }
    }
}

impl From<Volume> for Level {
    fn from(volume: Volume) -> Self {
        Self::new(f32::from(volume.percent) / 100., volume.muted)
    }
}

pub(crate) fn speaker(volume: Option<Volume>) -> char {
    volume.map_or('\u{e767}', |level| Level::from(level).glyph)
}

#[test]
fn mute_keeps_the_stored_level_and_zero_has_a_silent_glyph() {
    let level = |percent, muted| Level::from(Volume { percent, muted });
    assert_eq!(level(0, false).glyph, level(70, true).glyph);
    assert_ne!(level(1, false).glyph, level(0, false).glyph);
    assert_eq!(level(70, true).fraction, 0.7);
    assert_eq!(level(70, true).opacity, 0.45);
    assert_eq!(level(70, false).opacity, 1.);
}

pub(super) fn slider(
    v: &mut View,
    row: Rect,
    volume: Volume,
    mute: impl Into<String>,
    action: impl Into<String>,
) {
    let level = Level::from(volume);
    v.tool(row.at(0., 0., 32., 32.), level.glyph, mute);
    let rail = row.at(44., row.height * 0.5 - 2., row.width - 101., 4.);
    let fill = rail.width * level.fraction;
    v.rect(rail, 2., v.ink, 0.16);
    v.rect(
        Rect {
            width: fill,
            ..rail
        },
        2.,
        v.accent,
        level.opacity,
    );
    v.rect(rail.at(fill - 6., -4., 12., 12.), 6., v.ink, 1.);
    v.hit(rail.at(0., -14., rail.width, 32.), action);
    v.center(
        row.at(row.width - 49., 0., 49., 32.),
        format!("{}%", volume.percent),
        12.,
        v.ink,
        true,
    );
}

fn confirmation(v: &mut View, row: Rect, id: u64) {
    let force = row.at(6., 26., 104., 32.);
    let cancel = row.at(row.width - 82., 26., 76., 32.);
    let action = format!("mixForce:{id}");
    let face = v.button_face(force, &action, false);
    v.rect(face, 10., 0xc42b1c, 1.);
    v.center(face, "Force close", 12.5, 0xffffff, true);
    v.button_hit(force, action, 10.);
    let warning = row.at(112., 26., row.width - 196., 16.);
    v.center(warning, "Unsaved work", 11.5, v.ink, false);
    v.center(
        warning.at(0., 16., warning.width, 16.),
        "may be lost",
        11.5,
        v.ink,
        false,
    );
    v.button(cancel, "Cancel", "mixCancel", true);
}

fn draw_rows(
    v: &mut View,
    area: Rect,
    rows: Option<&[MixerRow]>,
    scroll: f32,
    example: bool,
    pending: Option<u64>,
) -> f32 {
    v.clip(Some(area));
    let Some(rows) = rows.filter(|rows| !rows.is_empty()) else {
        let text = if rows.is_none() {
            "App volume controls unavailable"
        } else {
            "No apps are using this output"
        };
        v.center(area.at(0., 6., area.width, 40.), text, 13., v.dim, false);
        return 0.;
    };
    let height = rows.len() as f32 * ROW;
    let limit = (height - area.height).max(0.);
    let offset = scroll.clamp(0., limit);
    for (i, app) in rows.iter().enumerate().skip((offset / ROW) as usize) {
        let y = i as f32 * ROW - offset;
        if y >= area.height {
            break;
        }
        let row = area.at(0., y, area.width - 7., 64.);
        v.rect(row, 13., v.ink, if v.over(row) { 0.09 } else { 0.045 });
        let x = if example { 12. } else { 36. };
        if !example {
            let icon = row.at(10., 5., 20., 20.);
            if let Some(id) = app.icon {
                v.app_icon(icon, id, &app.name);
            } else {
                v.icon(icon, '\u{e8a9}', 16., v.dim);
            }
        }
        v.text(
            row.at(x, 3., row.width - x - 63., 24.),
            &app.name,
            13.,
            v.ink,
            true,
        );
        if app.volume.muted {
            v.text(
                row.at(row.width - 58., 3., 54., 24.),
                "Muted",
                12.,
                v.dim,
                false,
            );
        }
        if !example {
            let power = row.at(row.width - 38., 26., 32., 32.);
            // The warning and name must both be visible before accepting a choice.
            if app.can_close && y >= 0. && y + row.height <= area.height {
                if pending == Some(app.id) {
                    confirmation(v, row, app.id);
                    continue;
                }
                v.tool(power, '\u{e7e8}', format!("mixClose:{}", app.id));
            } else {
                v.icon(
                    power,
                    '\u{e7e8}',
                    15.,
                    glass_ui::style::mix(v.base, v.dim, 0.42),
                );
            }
        }
        let prefix = if example { "exampleMix" } else { "mix" };
        slider(
            v,
            row.at(6., 26., row.width - if example { 12. } else { 48. }, 32.),
            app.volume,
            format!("{prefix}Mute:{}", app.id),
            format!("{prefix}Level:{}", app.id),
        );
    }
    if limit > 0. {
        let h = (area.height.powi(2) / height).max(12.);
        v.rect(
            area.at(area.width - 3., (area.height - h) * offset / limit, 3., h),
            1.5,
            v.dim,
            0.52,
        );
    }
    limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_levels_restore_by_name_without_windows_actions() {
        let mut mix = ExampleMix::restore(Some(
            &serde_json::json!({"trayVolume":{"Firefox":101,"Spotify":34}}),
        ));
        assert_eq!(mix.row(0).unwrap().volume.percent, 60);
        assert_eq!(mix.row(1).unwrap().volume.percent, 34);
        assert!(!mix.adjust(7, Some(50.)));
        assert!(mix.adjust(2, Some(105.)));
        assert!(mix.adjust(2, None));
        assert_eq!(mix.save()["Discord"], 100);
        let mut v = View::new(384., 468., (0., 0.), true);
        draw_rows(
            &mut v,
            Rect::new(0., 0., 350., 280.),
            Some(&mix.0),
            0.,
            true,
            None,
        );
        assert_eq!(v.hits.len(), 8);
        assert!(v.hits.iter().all(|h| h.action.starts_with("exampleMix")));
    }

    #[test]
    fn force_close_is_separate_from_the_slider_and_a_second_power_click() {
        use glass_ui::view::Paint;
        let id = u64::MAX;
        let mut row = MixerRow {
            id,
            name: "Music".into(),
            icon: Some(-4),
            can_close: true,
            volume: Volume {
                percent: 42,
                muted: false,
            },
        };
        let area = Rect::new(0., 0., 348., ROW);
        let render = |row: &MixerRow, pending: Option<u64>| {
            let mut v = View::new(area.width, area.height, (-1., -1.), false);
            draw_rows(
                &mut v,
                area,
                Some(std::slice::from_ref(row)),
                0.,
                false,
                pending,
            );
            v
        };
        let normal = render(&row, None);
        assert!(normal.layers[0].items.iter().any(
            |item| matches!(&item.paint, Paint::AppIcon(source, name, ..)
                    if source.primary() == -4 && name == "Music")
        ));
        let power = normal
            .hits
            .iter()
            .find(|h| h.action == format!("mixClose:{id}"))
            .unwrap();
        let slider = normal
            .hits
            .iter()
            .find(|h| h.action == format!("mixLevel:{id}"))
            .unwrap();
        assert!(slider.rect.x + slider.rect.width < power.rect.x);
        let confirm = render(&row, Some(id));
        assert_eq!(confirm.hits.len(), 2);
        assert!(confirm.hits.iter().any(|h| h.action == "mixCancel"));
        let force = confirm
            .hits
            .iter()
            .find(|h| h.action == format!("mixForce:{id}"))
            .unwrap();
        assert!(force.rect.x + force.rect.width < power.rect.x);
        assert!(confirm.layers[0].items.iter().any(|item|
            matches!(&item.paint, Paint::Text { value, .. } if value.contains("Unsaved work"))));
        row.can_close = false;
        assert!(
            render(&row, Some(id))
                .hits
                .iter()
                .all(|h| !h.action.starts_with("mixClose:") && !h.action.starts_with("mixForce:"))
        );
    }

    #[test]
    fn close_prompt_expires_and_rejects_changed_or_protected_targets() {
        let mut rows = ExampleMix::restore(None).0;
        let id = rows[0].id;
        assert!(ClosePrompt::new(&rows, id).is_none());
        rows[0].can_close = true;
        let mut prompt = ClosePrompt::new(&rows, id).unwrap();
        assert!(prompt.valid(&rows));
        rows.swap(0, 1);
        assert!(prompt.valid(&rows));
        assert!(!prompt.valid(&rows[..1]));
        rows[1].can_close = false;
        assert!(!prompt.valid(&rows));
        rows[1].can_close = true;
        rows[1].name.push('2');
        assert!(!prompt.valid(&rows));
        rows[1].name.pop();
        rows[1].id += 100;
        assert!(!prompt.valid(&rows));
        rows[1].id = id;
        prompt.expires = Instant::now();
        assert!(!prompt.valid(&rows));
    }

    #[test]
    fn app_slider_and_mute_follow_session_identity_after_scrolling() {
        let mut v = View::new(384., 410., (0., 0.), true);
        let area = Rect::new(16., 150., 352., 145.);
        let rows = (11..19)
            .map(|id| MixerRow {
                id,
                name: "Audio".into(),
                icon: None,
                can_close: false,
                volume: Volume {
                    percent: 65,
                    muted: false,
                },
            })
            .collect::<Vec<_>>();
        assert_eq!(list_height(height(None)), ROW);
        assert_eq!(list_height(height(Some(&rows[..2]))), 2. * ROW);
        assert_eq!(list_height(height(Some(&rows))), 6. * ROW);
        let end = draw_rows(&mut v, area, Some(&rows), 0., false, None);
        assert!(end > 0. && v.hits.iter().any(|h| h.action == "mixLevel:11"));
        v.hits.clear();
        draw_rows(&mut v, area, Some(&rows), end, false, None);
        for action in ["mixLevel:18", "mixMute:18"] {
            assert!(v.hits.iter().any(|h| h.action == action));
        }
        assert!(
            !v.hits
                .iter()
                .any(|h| matches!(h.action.as_str(), "master" | "mute" | "mixLevel:11"))
        );
        v.hits.clear();
        draw_rows(&mut v, area, None, end, false, None);
        assert!(v.hits.is_empty());
    }
}
