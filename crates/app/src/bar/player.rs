//! Intrinsic widths and content placement for the shared media and alert pill.
use super::{revision, track_revision, visible_track};
use crate::{desktop::Desktop, panels::player};
use glass_platform::{sources::Track, text_width};
use glass_ui::view::{Effect, Rect, View};

// Measure to the visible speaker, not the outer edge of its hit target.
const SPEAKER_EDGE: f32 = (26. - 15.) / 2.;
const CONTROL_STRIP: f32 = 3. + 3. * 26. + 3. + 26. - SPEAKER_EDGE;
const BARS: f32 = 15. + 4. * 5.5 + 3.;
const IDLE_STRIP: f32 = 3. * 26.;

#[derive(Default)]
pub(super) struct Pill {
    pub width: f32,
    pad: f32,
    side: f32,
    inner: f32,
    timer: Option<(String, f32, bool)>,
    greeting: String,
}

fn lines_width(primary: &str, secondary: &str) -> f32 {
    text_width(primary, 13., true).max(text_width(secondary, 11.5, false))
}

fn timer_label(focus: bool, paused: bool) -> &'static str {
    if focus {
        "Focus"
    } else if paused {
        "Paused"
    } else {
        "Timer"
    }
}

fn title_limit(controls: bool, screen: f32) -> f32 {
    if !controls {
        210.
    } else if screen <= 1100. {
        94.
    } else {
        144.
    }
}

fn strip_width(track: &Track, controls: bool, compact: bool) -> f32 {
    if track.volume_only() {
        5. + 26. - SPEAKER_EDGE
    } else if controls && compact {
        60.
    } else if controls {
        CONTROL_STRIP
    } else {
        BARS
    }
}

fn pill_width(requested: i32, natural: f32, controls: bool) -> f32 {
    if requested > 0 {
        (requested as f32).clamp(if controls { 215. } else { 98. }, 440.)
    } else {
        // Short rows like the idle controls don't need a fixed-width minimum.
        natural.ceil().clamp(98., 440.)
    }
}

impl Pill {
    pub fn new(d: &Desktop, screen: f32, inset: f32) -> Self {
        let height = if d.cfg.enabled("equal") {
            "size"
        } else {
            "pillHeight"
        };
        let side = if d.cfg.afterglow() {
            d.cfg.number(height) as f32 * 44. / 72.
        } else {
            (d.cfg.number(height) as f32 - 7.).min(31.)
        };
        let timer = d.home.timer();
        let track = visible_track(d);
        let controls = track.is_some_and(|t| !t.volume_only() && d.cfg.enabled("spotify"));
        let inset = if controls || track.is_some_and(Track::volume_only) {
            inset.max(SPEAKER_EDGE)
        } else {
            inset
        };
        let mut greeting = String::new();
        let inner = if let Some((title, body, _)) = &d.toast {
            16. + 10. + lines_width(title, body).min(345.)
        } else if d.shot.is_some() {
            side + 20. + text_width("Screenshot", 13., true) + 16.
        } else if d.meter.is_some() {
            16. + 20. + 120. + text_width("100%", 13., false)
        } else if let Some((_, _, paused)) = &timer {
            24. + 30.
                + 32.
                + text_width("000:00", 13., true)
                + text_width(timer_label(d.home.focus(), *paused), 13., false)
        } else if let Some(track) = track {
            // Reserve the scrolling viewport once per layout, independently
            // of titles, empty metadata and late cover artwork.
            let lines = if d.cfg.compact_layout() && controls {
                55.
            } else if track.volume_only() {
                let (title, artist) = player::metadata(track);
                lines_width(title, artist).min(title_limit(false, screen))
            } else {
                title_limit(controls, screen)
            };
            side + 10. + lines + strip_width(track, controls, d.cfg.compact_layout())
        } else if d.cfg.enabled("media") {
            IDLE_STRIP
        } else {
            greeting = player::greeting(d.time.hour, d.cfg.text("name"));
            7. + 10. + text_width(&greeting, 13., true)
        };
        let total = inner + 2. * inset;
        let width = pill_width(d.cfg.number("pillWidth"), total, controls);
        // Keep the artwork and buttons usable at the smallest manual width.
        let minimum = track
            .map_or(98., |t| {
                side + 10. + 20. + strip_width(t, controls, d.cfg.compact_layout())
            })
            .min(inner);
        let pad = inset.min((width - minimum).max(0.) / 2.);
        Self {
            width,
            pad,
            side,
            inner,
            timer,
            greeting,
        }
    }

    // Centre the intrinsic row inside a custom width. On compact pills let
    // the text/rail shrink before touching the artwork or interactive targets.
    fn row(&self, r: Rect) -> Rect {
        let width = self.inner.min(r.width - self.pad * 2.);
        r.at((r.width - width) / 2., 0., width, r.height)
    }

    pub fn shot_rect(&self, r: Rect, zoom: f32) -> Rect {
        let row = self.row(Rect::new(r.x, r.y, r.width / zoom, r.height / zoom));
        let side = self.side * zoom;
        r.at((row.x - r.x) * zoom, (r.height - side) / 2., side, side)
    }

    pub fn draw(&self, d: &Desktop, v: &mut View, r: Rect) {
        let row = self.row(r);
        let slot = |x, width| row.at(x, 0., width, row.height);
        let version = if let Some(alert) = &d.toast {
            revision(alert)
        } else if let Some(shot) = &d.shot {
            revision(shot.started)
        } else if let Some((percent, _)) = d.meter {
            revision(percent)
        } else if self.timer.is_some() {
            // Items repaint on each tick. Only entering the timer is a page change.
            revision("timer")
        } else if let Some(track) = visible_track(d) {
            track_revision(track, d.cfg.enabled("spotify"))
        } else {
            revision(&self.greeting)
        };
        if let Some(layer) = v.layers.last_mut() {
            layer.revision = version;
        }

        if let Some((title, msg, _)) = &d.toast {
            if *title == "Gmail" {
                crate::panels::gmail::logo(v, row.at(-2., (row.height - 22.) * 0.5, 22., 22.), 3.);
            } else {
                v.icon(slot(0., 16.), '\u{EA8F}', 16., v.ink);
            }
            let (first, second) = lines(slot(26., row.width - 26.));
            v.text(first, *title, 13., v.ink, true);
            v.text(second, msg, 11.5, v.dim, false);
        } else if let Some(shot) = &d.shot {
            d.home.draw_picture(v, self.shot_rect(r, 1.), &shot.image);
            v.text(
                slot(self.side + 10., row.width - self.side - 36.),
                "Screenshot",
                13.,
                v.ink,
                true,
            );
            v.icon(slot(row.width - 16., 16.), '\u{E70F}', 16., v.ink);
        } else if let Some((volume, _)) = d.meter {
            let value = format!("{volume}%");
            let width = text_width("100%", 13., false);
            let rail = row.at(26., (r.height - 5.) / 2., row.width - 36. - width, 5.);
            v.icon(
                slot(0., 16.),
                crate::panels::mixer::Level::new(f32::from(volume) / 100., false).glyph,
                16.,
                v.ink,
            );
            v.rect(rail, 2.5, v.ink, 0.15);
            v.rect(
                Rect {
                    width: rail.width * f32::from(volume) * 0.01,
                    ..rail
                },
                2.5,
                v.accent,
                1.,
            );
            v.center(slot(row.width - width, width), value, 13., v.ink, false);
        } else if let Some((duration, progress, paused)) = &self.timer {
            let value = text_width("000:00", 13., true);
            let label = timer_label(d.home.focus(), *paused);
            let show_ring = row.width >= value + 76.;
            let x = if show_ring { 34. } else { 0. };
            if show_ring {
                v.ring(
                    row.at(0., (r.height - 24.) / 2., 24., 24.),
                    1. - progress,
                    '\u{E916}',
                );
            }
            v.center(slot(x, value), duration, 13., v.ink, true);
            v.text(
                slot(x + value + 10., row.width - x - value - 52.),
                label,
                13.,
                v.ink,
                false,
            );
            let pause = row.at(row.width - 32., (r.height - 32.) / 2., 32., 32.);
            let face = v.button_face(pause, "home:pause", false);
            v.icon(
                face,
                if *paused { '\u{E768}' } else { '\u{E769}' },
                13.,
                v.ink,
            );
            v.button_hit(pause, "home:pause", 10.);
        } else if let Some(track) = visible_track(d) {
            self.music(d, v, row, track);
        } else if d.cfg.enabled("media") {
            idle_transport(v, row);
        } else {
            v.rect(
                row.at(0., (r.height - 7.) / 2., 7., 7.),
                3.5,
                v.accent_text(),
                1.,
            );
            v.text(slot(17., row.width - 17.), &self.greeting, 13., v.ink, true);
        }
    }

    fn music(&self, d: &Desktop, v: &mut View, row: Rect, track: &Track) {
        let controls = !track.volume_only() && d.cfg.enabled("spotify");
        let side = self.side;
        let art = row.at(0., (row.height - side) / 2., side, side);
        let compact = controls && d.cfg.compact_layout();
        if compact && v.over(art) {
            v.icon(art, speaker_glyph(d), 16., v.ink);
        } else {
            player::media_image(v, art, track, &d.cfg);
        }
        if compact {
            v.button_hit(art, "speaker", 7.);
        }
        let x = side + if compact { 8. } else { 10. };
        let space = row.width - x - strip_width(track, controls, d.cfg.compact_layout());
        let width = space.clamp(0., title_limit(controls, v.width));
        let text = row.at(x, 0., width, row.height);
        let (first, second) = if has_line(d, track) {
            playback_line(d, v, text.at(0., text.height - 3., width, 2.), track);
            lines(text.at(0., 0., width, text.height - 4.))
        } else {
            lines(text)
        };
        let (title, artist) = player::metadata(track);
        v.media_title(first, title, if compact { 11. } else { 13. });
        v.scrolling_text(
            second,
            artist,
            if compact { 10. } else { 11.5 },
            v.dim,
            false,
        );
        if controls || track.volume_only() {
            transport(d, v, row, track);
        } else {
            let playing = track.playing && v.motion;
            let height = if playing { 17. } else { 3. };
            for i in 0..5 {
                let tick = row.at(
                    row.width - 25. + 5.5 * f32::from(i),
                    (row.height - height) / 2.,
                    3.,
                    height,
                );
                if playing {
                    v.layer(format!("equaliser:{i}"), tick);
                    v.effect(Effect::Pulse { index: i });
                }
                v.rect(tick, 1.5, v.accent_text(), 1.);
            }
        }
    }
}

fn has_line(d: &Desktop, track: &Track) -> bool {
    d.cfg.enabled("mediaLine") && track.duration > 0 && !track.volume_only()
}

fn playback_line(d: &Desktop, v: &mut View, rail: Rect, track: &Track) {
    let position = player::media_position(track, d.home.seek_preview);
    let _ = player::progress_rail(v, rail, position, track.duration);
}

fn side_has_controls(d: &Desktop) -> bool {
    !super::transient_pill(d)
        && visible_track(d).is_none_or(|t| !t.volume_only() && d.cfg.enabled("spotify"))
}

pub(super) fn side_length(d: &Desktop) -> f32 {
    let minimum: f32 = if side_has_controls(d) { 108. } else { 80. };
    minimum.max(d.cfg.number("pillWidth") as f32)
}

pub(super) fn side(d: &Desktop, v: &mut View, r: Rect) {
    // Anchor the group inside its measured length. Extra padding never separates the buttons.
    let space = if side_has_controls(d) { 108. } else { 80. };
    let top = ((r.height - space) * 0.5).max(0.);
    let face = r.at(14., top + 8., 36., 36.);
    let title = r.at(4., top + 48., 56., 18.);
    let controls = r.at(2., top + 70., 60., 26.);
    if let Some((heading, msg, _)) = &d.toast {
        v.center(face, *heading, 10., v.ink, true);
        v.media_title(title, msg, 11.);
    } else if let Some(shot) = &d.shot {
        d.home.draw_picture(v, face, &shot.image);
        v.center(title, "Captured", 10., v.ink, false);
    } else if let Some((volume, _)) = d.meter {
        v.icon(face, speaker_glyph(d), 20., v.ink);
        v.center(title, format!("{volume}%"), 12., v.ink, true);
    } else if let Some((time, _, paused)) = d.home.timer() {
        v.icon(
            face,
            if paused { '\u{e768}' } else { '\u{e769}' },
            18.,
            v.ink,
        );
        v.button_hit(face, "home:pause", 12.);
        v.center(title, time, 12., v.ink, true);
    } else if let Some(track) = visible_track(d) {
        if v.over(face) {
            v.icon(face, speaker_glyph(d), 17., v.ink);
        } else {
            player::media_image(v, face, track, &d.cfg);
        }
        v.button_hit(face, "speaker", 8.);
        if has_line(d, track) {
            playback_line(
                d,
                v,
                face.at(2., face.height + 1., face.width - 4., 2.),
                track,
            );
        }
        let (name, artist) = player::metadata(track);
        if artist.is_empty() {
            v.media_title(title, name, 11.);
        } else {
            v.media_title(title.at(0., -3., title.width, 13.), name, 11.);
            v.scrolling_text(
                title.at(0., 10., title.width, 12.),
                artist,
                10.,
                v.dim,
                false,
            );
        }
        if !track.volume_only() && d.cfg.enabled("spotify") {
            transport(d, v, controls.at(-3., 0., 60., 26.), track);
        }
    } else {
        v.icon(face, '\u{e8d6}', 20., v.dim);
        v.center(title, "Media", 11., v.ink, true);
        v.page(controls, 60. / 78., idle_transport);
    }
}

fn idle_transport(v: &mut View, row: Rect) {
    // No publisher means no actionable commands. Leave the parent pill's
    // normal Home action intact, including clicks between these controls.
    let disabled = glass_ui::style::mix(v.base, v.dim, 0.72);
    for (index, (cmd, glyph, size, _)) in player::transport(None).into_iter().enumerate() {
        let button = row.at(26. * index as f32, (row.height - 26.) * 0.5, 26., 26.);
        if cmd == "play" {
            v.rect(button, 13., disabled, 1.);
            v.icon(button, glyph, size, v.base);
        } else {
            v.icon(button, glyph, size, disabled);
        }
    }
}

#[derive(Default)]
pub(crate) struct AudioPulse {
    level: f32,
    previous: f32,
    variation: f32,
    last_beat: Option<std::time::Instant>,
    listen_ticks: u8,
}

impl AudioPulse {
    pub fn active(&self) -> bool {
        self.listen_ticks > 0
    }

    /// Meter-only mode has one peak every 34 ms and no frequency information.
    /// Keep sustained output visible even while the onset detector is cooling down.
    pub fn level(&mut self, sample: Option<f32>, now: std::time::Instant) -> Option<f32> {
        let accent = self.onset(sample, now).unwrap_or_default();
        let peak = sample.filter(|p| (0.0..=1.0).contains(p))?;
        if peak <= 0.00045 {
            self.level *= 0.65;
            return None;
        }
        let quiet = 0.14 * peak / (peak + 0.001) * (0.02 / (peak + 0.02));
        let target = (peak.sqrt() * (0.9 + 0.25 * accent) + quiet).min(1.);
        self.level += (target - self.level) * if target > self.level { 0.9 } else { 0.35 };
        Some(self.level)
    }

    fn onset(&mut self, sample: Option<f32>, now: std::time::Instant) -> Option<f32> {
        let Some(peak) = sample.filter(|p| (0.0..=1.0).contains(p)) else {
            // A busy sampler is not a sudden silence followed by a fresh attack.
            self.listen_ticks = self.listen_ticks.saturating_sub(1);
            return None;
        };
        let audible = peak > 0.003;
        self.listen_ticks = if peak > 0.00045 {
            20
        } else {
            self.listen_ticks.saturating_sub(1)
        };
        let rise = peak - self.previous;
        self.previous = peak;
        // Scale the noise gate with the current signal. A loud passage must
        // not mask a quieter one while the rolling variation settles.
        let threshold = (self.variation * 0.85)
            .clamp(peak * 0.008, peak * 0.16)
            .max(0.0006);
        self.variation += (rise.abs() - self.variation) * 0.12;
        if !audible
            || rise < threshold
            || self
                .last_beat
                .is_some_and(|at| now.duration_since(at).as_millis() < 120)
        {
            return None;
        }
        self.last_beat = Some(now);
        // Compress large jumps smoothly instead of saturating on most beats.
        let contrast = (rise - threshold * 0.65) / (rise + threshold * 2. + peak * 0.11);
        Some(0.18 + 0.58 * contrast.sqrt() + 0.08 * peak.sqrt())
    }
}

fn lines(r: Rect) -> (Rect, Rect) {
    let spacing = (r.height / (13. + 11.5)).min(1.3);
    let first = 13. * spacing;
    let second = 11.5 * spacing;
    let y = (r.height - first - second) / 2.;
    (
        r.at(0., y, r.width, first),
        r.at(0., y + first, r.width, second),
    )
}

fn speaker_glyph(d: &Desktop) -> char {
    crate::panels::mixer::speaker(d.player_volume())
}

fn transport(d: &Desktop, v: &mut View, r: Rect, track: &Track) {
    let compact =
        (d.cfg.compact_layout() || super::themes::on_side(&d.cfg, "pill")) && !track.volume_only();
    let speaker = ("speaker", speaker_glyph(d), 15., true);
    let offsets = if compact {
        [60., 40., 20., 0.]
    } else {
        [107., 81., 55., 26.]
    };
    for ((cmd, glyph, size, enabled), offset) in player::transport(Some(track))
        .into_iter()
        .chain([speaker])
        .zip(offsets)
    {
        if track.volume_only() && cmd != "speaker" || compact && cmd == "speaker" {
            continue;
        }
        let edge = if compact { 20. } else { 26. };
        let right = if compact {
            r.width + 3.
        } else {
            r.width + SPEAKER_EDGE
        };
        let b = r.at(right - offset, (r.height - edge) * 0.5, edge, edge);
        let size = if compact { size * 0.8 } else { size };
        let hover = v.fade(cmd, v.over(b));
        let ink = if !enabled {
            glass_ui::style::mix(v.base, v.dim, 0.55)
        } else if cmd == "play" {
            player::play_face(
                v,
                b,
                track,
                d.home.seek_preview,
                d.cfg.enabled("mediaProgress"),
                hover,
            )
        } else {
            v.rect(
                b,
                13.,
                0xffffff,
                hover * if v.light_surface() { 0.56 } else { 0.11 },
            );
            v.ink
        };
        v.icon(b, glyph, size, ink);
        if enabled {
            let target = if cmd == "speaker" {
                Rect {
                    y: r.y,
                    height: r.height,
                    ..b
                }
            } else {
                b
            };
            v.button_hit(target, cmd, 13.)
        } else {
            v.hit(b, "inside")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::Paint;

    #[test]
    fn metadata_stays_above_the_progress_line_at_every_pill_height() {
        for height in 32..=86 {
            let area = Rect::new(7., 14., 118., height as f32 - 4.);
            let (first, second) = lines(area);
            assert!(first.y >= area.y - 0.001 && first.y + first.height <= second.y + 0.001);
            assert!(second.y + second.height <= area.y + area.height + 0.001);
        }
    }

    #[test]
    #[ignore = "offscreen desktop with Windows text metrics"]
    fn trial_pointer_timer_repaints_without_replaying_its_entrance() {
        let d = Desktop::new();
        let mut pill = Pill::new(&d, 2560., 20.);
        pill.inner = 200.;
        let draw = |p: &Pill| {
            let area = Rect::new(0., 0., 240., 44.);
            let mut view = View::new(240., 44., (-1., -1.), true);
            view.layer("bar:pill", area);
            p.draw(&d, &mut view, area);
            view.layers.pop().unwrap()
        };
        let idle = draw(&pill);
        pill.timer = Some(("25:00".into(), 0., false));
        let start = draw(&pill);
        pill.timer = Some(("24:59".into(), 1. / 1500., false));
        let tick = draw(&pill);
        assert_ne!(idle.revision, start.revision);
        assert!(start.items != tick.items);
        assert_eq!(start.revision, tick.revision);
    }

    #[test]
    fn idle_transport_keeps_the_media_panel_clickable_without_faking_playback() {
        let row = Rect::new(10., 0., IDLE_STRIP, 44.);
        let mut v = View::new(98., 44., (-1., -1.), true);
        v.hit(row, "player");
        idle_transport(&mut v, row);
        assert_eq!(v.hits.len(), 1);
        assert_eq!(v.hits[0].action, "player");
        let icons: Vec<_> = v.layers[0]
            .items
            .iter()
            .filter_map(|item| match &item.paint {
                Paint::Text {
                    value, icon: true, ..
                } => Some(value.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(icons, ["\u{E892}", "\u{E768}", "\u{E893}"]);
    }

    #[test]
    fn meter_sustains_a_glow_and_follows_changes_even_inside_the_cooldown() {
        let start = std::time::Instant::now();
        let mut pulse = AudioPulse::default();
        let mut step =
            |i, peak| pulse.level(peak, start + std::time::Duration::from_millis(i * 34_u64));
        let soft = step(0_u64, Some(0.04)).unwrap();
        assert!(step(1, Some(0.8)).unwrap() > soft + 0.4);
        for i in 2..40 {
            assert!(step(i, Some(0.1)).unwrap() > 0.25);
        }
        assert_eq!(step(40, None), None);
        assert_eq!(step(41, Some(0.)), None);
        for i in 42..70 {
            assert!(step(i, Some(0.0012)).unwrap() > 0.08);
        }
        assert!(pulse.active());
    }

    #[test]
    fn independent_beats_trigger_once_and_steady_audio_never_flickers() {
        let start = std::time::Instant::now();
        let mut pulse = AudioPulse::default();
        let mut step = |ms, value| pulse.onset(value, start + std::time::Duration::from_millis(ms));
        assert_eq!(step(0, Some(0.003)), None);
        assert!((0.70..0.84).contains(&step(34, Some(1.)).unwrap()));
        assert_eq!(step(68, Some(0.1)), None);
        assert_eq!(step(102, Some(1.)), None);
        assert_eq!(step(136, None), None);
        assert_eq!(step(170, Some(1.)), None);
        for i in 6..56 {
            assert_eq!(step(i * 34, Some(0.88 + (i % 2) as f32 * 0.002)), None);
        }
        assert!((0.5..=1.).contains(&step(2000, Some(0.94)).unwrap()));
        assert_eq!(step(2040, Some(f32::NAN)), None);
        for i in 1..=20 {
            assert_eq!(step(2040 + i * 34, Some(0.)), None);
        }
        assert!(!pulse.active());
    }

    #[test]
    fn quiet_attacks_survive_a_loud_passage_without_triggering_on_noise() {
        let start = std::time::Instant::now();
        let mut pulse = AudioPulse::default();
        let mut step =
            |ms, value| pulse.onset(Some(value), start + std::time::Duration::from_millis(ms));
        let loud = step(0, 0.95).unwrap();
        assert_eq!(step(34, 0.002), None);
        assert_eq!(step(102, 0.004), None);
        let soft = step(136, 0.007).unwrap();
        assert!((0.2..loud).contains(&soft));
        for i in 5..35 {
            assert_eq!(step(i * 34, 0.007 + (i % 2) as f32 * 0.0003), None);
        }
        assert!(step(1200, 0.009).is_some());
    }

    #[test]
    fn output_glow_uses_full_strength_range_and_feathers_inward() {
        let mut cfg = crate::settings::Settings::default();
        assert_eq!(cfg.number("mediaPulseStrength"), 80);
        for strength in [0, 28, 75, 100] {
            cfg.set_number("mediaPulseStrength", strength);
            assert_eq!(cfg.number("mediaPulseStrength"), strength);
        }
        let glow = glass_ui::view::MediaGlow {
            color: 0x65BDF0,
            radius: 22.,
            intensity: 0.8,
        };
        let mut previous = 1.1;
        let mut transmission = 1.;
        let mut depth = 0.;
        for item in glow.strokes(250., 44.) {
            let Paint::Outline(_, color, alpha, stroke) = item.paint else {
                panic!()
            };
            assert_eq!(color, glow.color);
            assert!(alpha <= 1. && alpha < previous);
            assert!(
                item.rect.y >= stroke * 0.5 && item.rect.y + stroke * 0.5 <= 44. * 0.38 + 0.001
            );
            transmission *= 1. - alpha;
            depth = stroke;
            previous = alpha;
        }
        assert!((0.65..0.67).contains(&(1. - transmission)));
        assert!((depth - 44. * 0.38).abs() < 0.001);
    }

    #[test]
    fn player_limits_follow_breakpoint_and_leave_room_for_transport() {
        assert_eq!(title_limit(true, 1100.), 94.);
        assert_eq!(title_limit(true, 1101.), 144.);
        assert_eq!(title_limit(false, 900.), 210.);
        let chrome = 2. * 20. + 31. + 10. + CONTROL_STRIP;
        assert_eq!(pill_width(0, chrome + title_limit(true, 1100.), true), 280.);
        assert_eq!(pill_width(0, chrome + title_limit(true, 2560.), true), 330.);
        assert_eq!(pill_width(0, chrome + 1., true), 187.);
    }

    #[test]
    fn fixed_width_overrides_content_with_mode_specific_bounds() {
        assert_eq!(pill_width(0, 183.6, false), 184.);
        assert_eq!(pill_width(30, 300., true), 215.);
        assert_eq!(pill_width(1, 300., false), 98.);
        assert_eq!(pill_width(450, 200., false), 440.);
        assert_eq!(pill_width(240, 130., true), 240.);
    }
}
