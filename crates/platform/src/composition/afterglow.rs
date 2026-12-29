//! Shared SVG paint values for the compositor and Direct2D. Positions are
//! relative to the glass body, excluding widget handles and layout padding.
use glass_ui::view::Afterglow;

pub(crate) struct Gradient {
    pub start_x: f32,
    pub end_x: f32,
    pub stops: [(f32, u32, f32); 3],
}

pub(crate) fn pane(base: u32, alpha: f32) -> Gradient {
    // Retain the artwork's colour differences when the user changes the tint.
    let tint = |rgb: u32| {
        let channel = |shift: u32| {
            let byte = |v: u32| ((v >> shift) & 255) as i32;
            (byte(rgb) + byte(base) - byte(0x161619)).clamp(0, 255) as u32
        };
        channel(16) << 16 | channel(8) << 8 | channel(0)
    };
    Gradient {
        start_x: 0.1,
        end_x: 0.9,
        stops: [(0., 0x49322f), (0.55, 0x292329), (1., 0x1b1921)]
            .map(|(offset, rgb)| (offset, tint(rgb), alpha)),
    }
}

pub(crate) fn rim(kind: Afterglow, rgb: u32) -> Gradient {
    let stops = match kind {
        Afterglow::Pill => [(0., 0.50), (0.44, 0.12), (1., 0.24)],
        Afterglow::Pane => [(0., 0.47), (0.52, 0.13), (1., 0.23)],
    };
    Gradient {
        start_x: 0.,
        end_x: 0.,
        stops: stops.map(|(offset, alpha)| (offset, rgb, alpha)),
    }
}

pub(crate) fn weight(kind: Afterglow, height: f32) -> f32 {
    match kind {
        Afterglow::Pill => 1.6 * (height / 72.),
        Afterglow::Pane => 1.3,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shadow {
    pub rgb: u32,
    pub offset: f32,
    pub blur_radius: f32,
    pub opacity: f32,
}

pub(super) fn shadows(kind: Option<Afterglow>, height: f32, amount: f32) -> [Shadow; 2] {
    let (rgb, offset, scale) = match kind {
        Some(Afterglow::Pill) => (0x060811, 13., height / 72.),
        Some(Afterglow::Pane) => (0x080710, 12., 1.),
        None => {
            return [
                Shadow {
                    rgb: 0,
                    offset: 7.,
                    blur_radius: 26.,
                    opacity: 0.57 * amount,
                },
                Shadow {
                    rgb: 0,
                    offset: 2.,
                    blur_radius: 7.,
                    opacity: 0.32 * amount,
                },
            ];
        }
    };
    // SVG specifies Gaussian standard deviation. Convert to the kernel's
    // radius (3 sigma) before DPI scaling. Only the slider's 100–140% range
    // needs the second, coincident shadow.
    [amount.min(1.), (amount - 1.).max(0.)].map(|opacity| Shadow {
        rgb,
        offset: offset * scale,
        blur_radius: 30. * scale,
        opacity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Afterglow::{Pane, Pill};

    #[test]
    fn taskbar_matches_the_72_unit_source_and_scales_with_height() {
        assert_eq!(
            rim(Pill, 0xffffff).stops,
            [
                (0., 0xffffff, 0.5),
                (0.44, 0xffffff, 0.12),
                (1., 0xffffff, 0.24),
            ]
        );
        for scale in [0.5, 1., 1.5] {
            let height = 72. * scale;
            assert_eq!(weight(Pill, height), 1.6 * scale);
            let [far, near] = shadows(Some(Pill), height, 0.58);
            assert_eq!(
                far,
                Shadow {
                    rgb: 0x060811,
                    offset: 13. * scale,
                    blur_radius: 30. * scale,
                    opacity: 0.58
                }
            );
            assert_eq!(near.opacity, 0.);
        }
    }

    #[test]
    fn pane_gradients_and_shadows_match_the_widget_artwork() {
        let tint = pane(0x161619, 0.93);
        assert_eq!((tint.start_x, tint.end_x), (0.1, 0.9));
        assert_eq!(
            tint.stops,
            [
                (0., 0x49322f, 0.93),
                (0.55, 0x292329, 0.93),
                (1., 0x1b1921, 0.93)
            ]
        );
        assert_eq!(weight(Pane, 312.), 1.3);
        assert_eq!(
            rim(Pane, 0xffffff).stops,
            [
                (0., 0xffffff, 0.47),
                (0.52, 0xffffff, 0.13),
                (1., 0xffffff, 0.23),
            ]
        );
        assert_eq!(
            shadows(Some(Pane), 312., 0.62)[0],
            Shadow {
                rgb: 0x080710,
                offset: 12.,
                blur_radius: 30.,
                opacity: 0.62
            }
        );
        assert_eq!(pane(0x17181c, 0.4).stops[1], (0.55, 0x2a252c, 0.4));
        assert!(shadows(Some(Pane), 312., 1.4)[1].opacity > 0.);
        assert_eq!(
            shadows(None, 312., 1.)[1],
            Shadow {
                rgb: 0,
                offset: 2.,
                blur_radius: 7.,
                opacity: 0.32
            }
        );
    }
}
