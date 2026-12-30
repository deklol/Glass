//! The picker and the renderer resolve the same light and dark palettes.
use super::{Settings, themes};
use glass_ui::{
    style::{self, bright, mix, parse_hex, readable},
    view::{EffectColours, View},
};

pub(crate) const PALETTES: &[&str] = &[
    "Custom", "Cobalt", "Lagoon", "Orchid", "Ember", "Sage", "Rose", "Graphite",
];
pub(crate) const OVERRIDES: &[&str] = &[
    "surfaceColor",
    "textColor",
    "underlightColor",
    "glowColor",
    "liquidColor",
    "indicatorColor",
];

struct Colours {
    base: u32,
    ink: u32,
    dim: u32,
    accent: u32,
    effects: EffectColours,
}

pub(crate) fn light(cfg: &Settings, system_light: bool) -> bool {
    if matches!(cfg.text("theme"), "Frosted" | "Metro") {
        return match cfg.text("themeMode") {
            "Light" => true,
            "Dark" => false,
            _ => system_light,
        };
    }
    is_light(cfg.text("theme"), system_light)
}

fn is_light(theme: &str, system_light: bool) -> bool {
    match theme {
        "Light" => true,
        "System" | "Frosted" | "Metro" => system_light,
        _ => themes::design(theme).is_some_and(|d| bright(d.surface)),
    }
}

// Afterglow uses the colours in docs/images/glass.svg. Changing palettes
// keeps its white glass edge and typography while replacing the effect hues.
fn palette(name: &str, light: bool, theme: &str) -> (u32, u32, EffectColours) {
    let afterglow = theme == "Afterglow";
    if name == "Custom"
        && let Some(d) = themes::design(theme)
    {
        let (surface, accent) = match (theme, light) {
            ("Frosted", false) => (0x161825, 0xabc9ff),
            ("Metro", false) => (0x10486a, 0x56c9ff),
            _ => (d.surface, d.accent),
        };
        return (surface, accent, EffectColours::default());
    }
    let mut effects = EffectColours {
        rim: afterglow.then_some(0xffffff),
        ..EffectColours::default()
    };
    let i = usize::from(light && !afterglow);
    let (surface, accent, glow, liquid) = match name {
        "Custom" if afterglow => {
            effects.underlight = Some(0xffca93);
            effects.indicator = Some(0xf4b489);
            effects.glow = Some(0x79eaca);
            effects.liquid = Some(0xe3d4ff);
            return (0x161619, 0xffbe8f, effects);
        }
        "Cobalt" => (
            [0x0c182e, 0xe9f2ff],
            [0x80beff, 0x61a7fc],
            0x69e4ff,
            0xa4aaff,
        ),
        "Lagoon" => (
            [0x082426, 0xe3faf6],
            [0x62eacb, 0x37c7b1],
            0x53c7ff,
            0x8df8d9,
        ),
        "Orchid" => (
            [0x20172f, 0xf5edff],
            [0xcba5ff, 0xb98cee],
            0xfe91c7,
            0x9fb4ff,
        ),
        "Ember" => (
            [0x281914, 0xfff0df],
            [0xffae66, 0xfa914d],
            0xff795f,
            0xffcf83,
        ),
        "Sage" => (
            [0x14221c, 0xeff6e8],
            [0xb0de96, 0x92bd75],
            0xffcf72,
            0x83e3bf,
        ),
        "Rose" => (
            [0x2c1620, 0xffeff3],
            [0xff9fad, 0xf58298],
            0xffb980,
            0xe5a2f7,
        ),
        "Graphite" => (
            [0x14171b, 0xf1f3f6],
            [0xd3dbe3, 0xaebbc8],
            0xaabfd4,
            0xe5ecf3,
        ),
        _ => return ([style::BASE, 0xf9f8f5][i], style::ACCENT, effects),
    };
    effects.glow = Some(glow);
    effects.liquid = Some(liquid);
    (surface[i], accent[i], effects)
}

pub(crate) fn sample(cfg: &Settings, name: &str, system_light: bool) -> u32 {
    palette(name, light(cfg, system_light), cfg.text("theme")).1
}

pub(crate) fn theme_sample(name: &str, system_light: bool) -> (u32, u32) {
    let (surface, accent, _) = palette("Custom", is_light(name, system_light), name);
    (surface, accent)
}

fn resolve(cfg: &Settings, light: bool) -> Colours {
    // Only explicit values take precedence. Schema defaults for earlier
    // versions must not mask the selected palette or overwrite a saved tint.
    let colour = |key: &str| parse_hex(cfg.colour_override(key)?);
    let afterglow = cfg.text("theme") == "Afterglow";
    let (surface, accent, effects) = palette(cfg.text("palette"), light, cfg.text("theme"));
    let base = colour("surfaceColor").unwrap_or(surface);
    let (primary, secondary) = if bright(base) {
        (0x18181b, 0x45454c)
    } else if afterglow {
        (0xfbfbfc, 0xc8c6d2)
    } else {
        (style::INK, style::DIM)
    };
    let ink = readable(colour("textColor").unwrap_or(primary), base);
    let dim = if ink == primary {
        secondary
    } else {
        mix(ink, base, 0.16)
    };
    Colours {
        base,
        ink,
        dim: readable(dim, base),
        accent: colour("accent").unwrap_or(accent),
        effects: EffectColours {
            underlight: colour("underlightColor").or(effects.underlight),
            glow: colour("glowColor").or(effects.glow),
            liquid: colour("liquidColor").or(effects.liquid),
            indicator: colour("indicatorColor").or(effects.indicator),
            ..effects
        },
    }
}

pub(crate) fn apply(cfg: &Settings, v: &mut View) {
    let theme = resolve(cfg, light(cfg, v.system_light));
    v.base = theme.base;
    v.ink = theme.ink;
    v.dim = theme.dim;
    v.accent = theme.accent;
    v.effects = theme.effects;
}

pub(crate) fn preview(cfg: &Settings, key: &str, light: bool) -> u32 {
    let c = resolve(cfg, light);
    match key {
        "surfaceColor" => c.base,
        "textColor" => c.ink,
        "underlightColor" => c.effects.underlight.unwrap_or(c.accent),
        "glowColor" => c.effects.glow.unwrap_or(c.accent),
        "liquidColor" => c.effects.liquid.unwrap_or(c.accent),
        "indicatorColor" => c
            .effects
            .indicator
            .unwrap_or_else(|| style::accent_text(c.accent, c.base)),
        "stripColor" => parse_hex(cfg.text(key)).unwrap_or(c.base),
        _ if key.starts_with("pillColor.") => parse_hex(cfg.text(key)).unwrap_or(c.base),
        _ => c.accent,
    }
}

pub(crate) fn reset(cfg: &mut Settings, key: &str) {
    if key == "accent" || OVERRIDES.contains(&key) {
        cfg.values.remove(key);
    }
}

pub(crate) fn clear(cfg: &mut Settings) {
    cfg.values.remove("accent");
    for &key in OVERRIDES {
        cfg.values.remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_theme_swatches_match_every_default_and_keep_labels_legible() {
        let mut cfg = Settings::default();
        let mut view = View::new(1., 1., (0., 0.), true);
        for &name in themes::NAMES {
            cfg.set_text("theme", name);
            assert_eq!(cfg.text("theme"), name);
            assert_eq!(cfg.enabled("mono"), name == "Minimalist");
            for system in [true, false] {
                view.system_light = system;
                apply(&cfg, &mut view);
                assert_eq!(theme_sample(name, system), (view.base, view.accent));
                for ink in [view.ink, view.dim] {
                    assert!(style::contrast(ink, view.base) >= 4.5, "{name}");
                }
            }
        }
    }

    #[test]
    fn now_playing_and_appearance_edit_the_same_glow_colour() {
        let mut cfg = Settings::default();
        assert!(
            cfg.pill_rows("pill")
                .iter()
                .any(|row| row.key == "glowColor")
        );
        cfg.set_text("glowColor", "#00E9AA");
        assert_eq!(preview(&cfg, "glowColor", false), 0x00e9aa);
        cfg.reset_colour("glowColor");
        assert_eq!(preview(&cfg, "glowColor", false), style::ACCENT);
    }

    #[test]
    fn untouched_settings_keep_both_original_themes() {
        let mut cfg = Settings::default();
        let mut view = View::new(1., 1., (0., 0.), true);
        cfg.set_text("theme", "System");
        for (system, base, ink, dim) in [
            (true, 0xf9f8f5, 0x18181b, 0x45454c),
            (false, style::BASE, style::INK, style::DIM),
        ] {
            view.system_light = system;
            apply(&cfg, &mut view);
            assert_eq!((view.base, view.ink, view.dim), (base, ink, dim));
            assert_eq!(view.effects, EffectColours::default());
            assert_eq!(view.accent, style::ACCENT);
        }
    }

    #[test]
    fn all_palettes_match_their_swatches_and_keep_text_visible() {
        let mut cfg = Settings::default();
        cfg.set_text("theme", "System");
        for light in [false, true] {
            for &name in PALETTES {
                cfg.set_text("palette", name);
                let c = resolve(&cfg, light);
                assert_eq!(c.accent, sample(&cfg, name, light));
                assert_eq!(bright(c.base), light);
                for ink in [c.ink, c.dim, style::accent_text(c.accent, c.base)] {
                    assert!(style::contrast(ink, c.base) >= 4.5, "{name}");
                }
                assert_eq!(c.effects.glow.is_none(), name == "Custom");
                assert_eq!(c.effects.liquid.is_none(), name == "Custom");
            }
        }
    }

    #[test]
    fn afterglow_matches_the_artwork_in_both_windows_modes() {
        let mut cfg = Settings::default();
        cfg.set_text("palette", "Cobalt");
        cfg.set_text("theme", "Afterglow");
        assert_eq!(cfg.text("palette"), "Custom");
        let mut view = View::new(1., 1., (0., 0.), true);
        for system in [false, true] {
            view.system_light = system;
            apply(&cfg, &mut view);
            assert!(!light(&cfg, system));
            assert_eq!(view.base, 0x161619);
            assert_eq!((view.ink, view.dim), (0xfbfbfc, 0xc8c6d2));
            assert_eq!(view.accent, 0xffbe8f);
            assert_eq!(view.accent, sample(&cfg, "Custom", system));
            assert_eq!(view.effects.rim, Some(0xffffff));
            for (key, expected) in [
                ("underlightColor", 0xffca93),
                ("glowColor", 0x79eaca),
                ("liquidColor", 0xe3d4ff),
                ("indicatorColor", 0xf4b489),
            ] {
                assert_eq!(preview(&cfg, key, false), expected);
                assert!(style::contrast(expected, view.base) >= 4.5);
            }
        }
        cfg.set_text("theme", "Dark");
        // Switching back restores Dark's own palette and drops Afterglow's rim.
        assert_eq!(cfg.text("palette"), "Cobalt");
        apply(&cfg, &mut view);
        assert_eq!((view.base, view.accent), (0x0c182e, 0x80beff));
        assert_eq!(
            view.effects,
            EffectColours {
                glow: Some(0x69e4ff),
                liquid: Some(0xa4aaff),
                ..EffectColours::default()
            }
        );
        cfg.set_text("palette", "Custom");
        apply(&cfg, &mut view);
        assert_eq!(view.effects, EffectColours::default());
        assert_eq!(view.dim, style::DIM);
    }

    #[test]
    fn compact_artwork_and_clock_are_defaults_only() {
        let mut cfg = Settings::default();
        cfg.set_text("theme", "Afterglow");
        assert_eq!(cfg.text("mediaImage"), "Automatic");
        assert_eq!(cfg.text("clock"), "24 h");
        assert_eq!(cfg.text("taskbarDate"), "Hidden");
        assert_eq!(cfg.taskbar_time(), "24 h");
        cfg.toggle("afterglowLayout");
        assert_eq!(cfg.text("mediaImage"), "Automatic");
        assert_eq!(cfg.text("clock"), "12 h");
        assert_eq!(cfg.text("taskbarDate"), "Full");
        cfg.set_text("mediaImage", "App icon");
        cfg.set_text("clock", "12 h");
        cfg.set_text("taskbarDate", "Full");
        cfg.set_text("taskbarTime", "24 h seconds");
        cfg.toggle("afterglowLayout");
        assert_eq!(cfg.text("mediaImage"), "App icon");
        assert_eq!(cfg.text("clock"), "12 h");
        assert_eq!(cfg.text("taskbarDate"), "Full");
        assert_eq!(cfg.taskbar_time(), "24 h seconds");
    }

    #[test]
    fn afterglow_respects_manual_overrides_and_palette_changes() {
        let mut cfg = Settings::default();
        cfg.set_text("accent", "#ffe1aa");
        cfg.set_text("glowColor", "#b97f85");
        cfg.set_text("surfaceColor", "#fafffc");
        cfg.set_text("theme", "Afterglow");
        let c = resolve(&cfg, false);
        assert_eq!(c.base, 0xfafffc);
        assert_eq!(c.accent, 0xffe1aa);
        assert_eq!(c.effects.glow, Some(0xb97f85));
        for ink in [c.ink, c.dim] {
            assert!(style::contrast(ink, c.base) >= 4.5);
        }
        clear(&mut cfg);
        assert_eq!(preview(&cfg, "glowColor", false), 0x79eaca);
        cfg.set_text("palette", "Orchid");
        let c = resolve(&cfg, false);
        assert_eq!(c.accent, sample(&cfg, "Orchid", true));
        assert_eq!(c.base, 0x20172f);
        assert_eq!(c.effects.rim, Some(0xffffff));
        assert_eq!(c.effects.glow, Some(0xfe91c7));
        assert_eq!(c.effects.indicator, None);
    }

    #[test]
    fn overrides_win_without_altering_other_fields_or_erasing_low_contrast_preferences() {
        let mut cfg = Settings::default();
        cfg.set_text("accent", "#52a1a6");
        cfg.set_text("stripColor", "#781937");
        for &key in OVERRIDES {
            cfg.set_text(key, "#00ffff");
        }
        cfg.set_text("palette", "Orchid");
        let mut view = View::new(1., 1., (0., 0.), true);
        apply(&cfg, &mut view);
        assert_eq!(view.accent, 0x52a1a6);
        assert_eq!(view.base, 0x00ffff);
        assert!(style::contrast(view.ink, view.base) >= 4.5);
        assert_eq!(cfg.text("textColor"), "#00ffff");
        assert_eq!(preview(&cfg, "textColor", false), view.ink);
        assert_eq!(view.effects.indicator, Some(view.base));
        assert_eq!(view.effects.underlight, Some(view.base));
        assert_eq!(view.liquid_colour(), view.base);
        assert_eq!(view.effects.glow, Some(view.base));
        reset(&mut cfg, "glowColor");
        assert_ne!(preview(&cfg, "glowColor", false), view.base);
        assert_eq!(preview(&cfg, "liquidColor", false), view.base);
        clear(&mut cfg);
        assert_eq!(cfg.text("stripColor"), "#781937");
        assert_eq!(cfg.text("palette"), "Orchid");
        assert_eq!(
            preview(&cfg, "accent", false),
            sample(&cfg, "Orchid", false)
        );
    }
}
