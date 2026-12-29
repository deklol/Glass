//! The picker and the renderer resolve the same light and dark palettes.
use super::Settings;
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
    match cfg.text("theme") {
        "Light" => true,
        "System" => system_light,
        _ => false,
    }
}

// Each pair is dark then light. The media glow and liquid reflection have
// their own hues. In Custom mode every effect follows the original accent.
fn palette(name: &str, light: bool) -> (u32, u32, Option<u32>, Option<u32>) {
    let i = usize::from(light);
    let (surface, accent, glow, liquid) = match name {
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
        _ => return ([style::BASE, 0xf9f8f5][i], style::ACCENT, None, None),
    };
    (surface[i], accent[i], Some(glow), Some(liquid))
}

pub(crate) fn sample(name: &str, light: bool) -> u32 {
    palette(name, light).1
}

fn resolve(cfg: &Settings, light: bool) -> Colours {
    // Only explicit values take precedence. Schema defaults for earlier
    // versions must not mask the selected palette or overwrite a saved tint.
    let colour = |key: &str| parse_hex(cfg.values.get(key)?.as_str()?);
    let (surface, accent, glow, liquid) = palette(cfg.text("palette"), light);
    let base = colour("surfaceColor").unwrap_or(surface);
    let (primary, secondary) = if bright(base) {
        (0x18181b, 0x45454c)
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
            underlight: colour("underlightColor"),
            glow: colour("glowColor").or(glow),
            liquid: colour("liquidColor").or(liquid),
            indicator: colour("indicatorColor"),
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
        for light in [false, true] {
            for &name in PALETTES {
                cfg.set_text("palette", name);
                let c = resolve(&cfg, light);
                assert_eq!(c.accent, sample(name, light));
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
        assert_eq!(preview(&cfg, "accent", false), sample("Orchid", false));
    }
}
