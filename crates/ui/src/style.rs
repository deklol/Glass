//! Logical pixels and sRGB values from the approved dark preset.
pub const INK: u32 = 0xfbfbfc;
pub const DIM: u32 = 0xe0e1e3;
pub const BASE: u32 = 0x161619;
pub const ACCENT: u32 = 0xf4b489;
pub const TINT: u8 = 58;
pub const SHADOW: u8 = 65;

pub fn parse_hex(value: &str) -> Option<u32> {
    let digits = value.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

// Decode each sRGB channel once. The UI also uses this for every glass rim,
// so a colour change needn't put three exponentiations on the drawing path.
fn luminance(rgb: u32) -> f32 {
    static LINEAR: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| {
            let value = i as f32 / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let [_, r, g, b] = rgb.to_be_bytes();
    let channel = &*LINEAR;
    0.2126 * channel[r as usize] + 0.7152 * channel[g as usize] + 0.0722 * channel[b as usize]
}

/// Black offers more contrast than white above this relative luminance.
pub fn bright(rgb: u32) -> bool {
    luminance(rgb) > 0.179
}

pub fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Keep the requested colour when legible. Otherwise mix just enough black
/// or white into its displayed value, leaving the stored preference intact.
pub fn readable(foreground: u32, background: u32) -> u32 {
    if contrast(foreground, background) >= 4.5 {
        return foreground;
    }
    let pole = if bright(background) { 0 } else { 0xffffff };
    let (mut low, mut high) = (0, 255);
    while high - low > 1 {
        let mid = (low + high) / 2;
        if contrast(mix(foreground, pole, mid as f32 / 255.), background) < 4.5 {
            low = mid;
        } else {
            high = mid;
        }
    }
    mix(foreground, pole, high as f32 / 255.)
}

pub fn accent_text(accent: u32, base: u32) -> u32 {
    let text = if bright(base) {
        mix(accent, 0, 0.48)
    } else {
        accent
    };
    readable(text, base)
}

/// White 1 px rim over the directional inset from the reference. Return
/// straight sRGB grey and alpha for both D2D and the animated plate.
pub fn rim_edge(white: u8) -> (u8, u8) {
    // Explicit widget themes use only the white outline.
    if matches!(white, 51 | 145) {
        return (255, white);
    }
    let light = white > 128;
    let base = f32::from(white);
    let inset = if light { 17. } else { 12. };
    let alpha = base + inset * (1. - base / 255.);
    let grey = if light { 255. * base / alpha } else { 255. };
    (grey.round() as u8, alpha.round() as u8)
}

pub fn mix(from: u32, to: u32, amount: f32) -> u32 {
    let component = |shift: u32| {
        let a = ((from >> shift) & 255) as f32;
        let b = ((to >> shift) & 255) as f32;
        (a + (b - a) * amount.clamp(0., 1.)).round() as u32
    };
    component(16) << 16 | component(8) << 8 | component(0)
}

#[derive(Debug, PartialEq)]
pub struct Backing {
    pub opacity: f32,
    pub shadow: f32,
    pub blur: f32,
    pub saturation: f32,
}

impl Backing {
    /// An override never changes the individual preference. None removes the
    /// entire backing, including the rim, without hiding foreground content.
    pub fn resolve(local: u8, shared: Option<u8>, shadow: u8) -> Option<Self> {
        Self::new(
            f32::from(shared.unwrap_or(local)) / 100.,
            f32::from(shadow) / 100.,
            28.,
        )
    }

    pub fn new(opacity: f32, shadow: f32, blur: f32) -> Option<Self> {
        let opacity = opacity.clamp(0., 1.);
        let strength = (opacity * 3.).min(1.);
        (opacity > 0.).then_some(Self {
            opacity,
            shadow: shadow.clamp(0., 1.4),
            blur: blur * strength,
            saturation: 1. + 0.42 * strength,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_exact_rgb_and_measure_green_and_blue_independently_of_red() {
        assert_eq!(parse_hex("#Ace0FF"), Some(0xace0ff));
        for invalid in ["", "Ace0FF", "#+00001", "#fff", "#aa2211ff", "#🎨00"] {
            assert_eq!(parse_hex(invalid), None);
        }
        assert!(bright(0x00ffff));
        assert!(!bright(0xb00020));
        assert!((contrast(0, 0xffffff) - 21.).abs() < 0.001);
        assert_eq!(readable(INK, BASE), INK);
        for channel in 0..=255 {
            let surface = channel * 0x010101;
            assert!(contrast(readable(surface, surface), surface) >= 4.5);
        }
    }

    #[test]
    fn rim_composites_the_white_outline_above_the_directional_inset() {
        assert_eq!(rim_edge(40), (255, 50));
        assert_eq!(rim_edge(166), (246, 172));
        assert_eq!(rim_edge(51), (255, 51));
        assert_eq!(rim_edge(145), (255, 145));
    }

    #[test]
    fn shadow_strength_matches_the_full_slider_range() {
        let strength = |shadow| Backing::resolve(TINT, None, shadow).unwrap().shadow;
        assert_eq!(strength(120), 1.2);
        assert_eq!(strength(140), 1.4);
        assert_eq!(strength(255), 1.4);
    }

    #[test]
    fn zero_removes_every_layer_and_the_override_is_reversible() {
        assert_eq!(Backing::resolve(0, None, 70), None);
        assert_eq!(Backing::resolve(58, Some(0), 70), None);
        assert_eq!(Backing::resolve(0, Some(100), 0).unwrap().shadow, 0.);
        assert_eq!(Backing::resolve(58, None, 70).unwrap().opacity, 0.58);
    }
}
