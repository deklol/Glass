//! Logical pixels and sRGB values from the approved dark preset.
pub const INK: u32 = 0xfbfbfc;
pub const DIM: u32 = 0xe0e1e3;
pub const BASE: u32 = 0x161619;
pub const ACCENT: u32 = 0xf4b489;
pub const TINT: u8 = 58;
pub const SHADOW: u8 = 65;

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
