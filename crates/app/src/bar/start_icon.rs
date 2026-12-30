//! Start marks use a 20-unit canvas and the current theme's foreground.
use Part::*;
use Tone::*;
use glass_ui::view::{Rect, View};

#[derive(Clone, Copy)]
enum Tone {
    Ink,
    Soft,
    Red,
    Green,
    Blue,
    Gold,
}

#[derive(Clone, Copy)]
enum Part {
    Fill(u8, u8, u8, u8, u8, Tone),
    Outline(u8, u8, u8, u8, u8, Tone),
    Line(u8, u8, u8, u8, Tone),
}

macro_rules! marks {
    ($($name:literal => $parts:expr),+ $(,)?) => {
        pub(crate) const NAMES: &[&str] = &["Windows", "Glass", "Linux", "Applications", "Search", $($name),+];
        fn parts(name: &str) -> &'static [Part] {
            match name {
                $($name => $parts,)+
                _ => &[],
            }
        }
    };
}

marks! {
    "Windows mono" => &[
        Fill(0, 0, 9, 9, 0, Ink),
        Fill(11, 0, 9, 9, 0, Ink),
        Fill(0, 11, 9, 9, 0, Ink),
        Fill(11, 11, 9, 9, 0, Ink),
    ],
    "Layers" => &[
        Line(1, 6, 10, 1, Ink),
        Line(10, 1, 19, 6, Ink),
        Line(19, 6, 10, 11, Ink),
        Line(10, 11, 1, 6, Ink),
        Line(1, 10, 10, 15, Ink),
        Line(10, 15, 19, 10, Ink),
        Line(1, 14, 10, 19, Ink),
        Line(10, 19, 19, 14, Ink),
    ],
    "Four dots" => &[
        Fill(0, 0, 9, 9, 4, Ink),
        Fill(11, 0, 9, 9, 4, Soft),
        Fill(0, 11, 9, 9, 4, Soft),
        Fill(11, 11, 9, 9, 4, Ink),
    ],
    "Classic" => &[
        Fill(0, 0, 9, 9, 0, Red),
        Fill(11, 0, 9, 9, 0, Green),
        Fill(0, 11, 9, 9, 0, Blue),
        Fill(11, 11, 9, 9, 0, Gold),
    ],
    "Pearl" => &[
        Fill(0, 0, 9, 9, 2, Ink),
        Fill(11, 0, 9, 9, 2, Ink),
        Fill(0, 11, 9, 9, 2, Ink),
        Fill(11, 11, 9, 9, 2, Ink),
    ],
    "Outline" => &[
        Outline(1, 1, 7, 7, 1, Ink),
        Outline(12, 1, 7, 7, 1, Ink),
        Outline(1, 12, 7, 7, 1, Ink),
        Outline(12, 12, 7, 7, 1, Ink),
    ],
    "Mosaic" => &[
        Fill(0, 0, 7, 12, 1, Ink),
        Fill(9, 0, 11, 7, 1, Ink),
        Fill(0, 14, 7, 6, 1, Ink),
        Fill(9, 9, 11, 11, 1, Ink),
    ],
    "Launchpad" => &[
        Fill(1, 1, 4, 4, 2, Ink),
        Fill(8, 1, 4, 4, 2, Ink),
        Fill(15, 1, 4, 4, 2, Ink),
        Fill(1, 8, 4, 4, 2, Ink),
        Fill(8, 8, 4, 4, 2, Ink),
        Fill(15, 8, 4, 4, 2, Ink),
        Fill(1, 15, 4, 4, 2, Ink),
        Fill(8, 15, 4, 4, 2, Ink),
        Fill(15, 15, 4, 4, 2, Ink),
    ],
    "Orbit" => &[
        Outline(1, 1, 18, 18, 9, Ink),
        Fill(6, 6, 8, 8, 4, Ink),
    ],
    "Spark" => &[
        Fill(0, 0, 9, 9, 2, Ink),
        Fill(13, 2, 6, 6, 3, Ink),
        Fill(0, 11, 9, 9, 2, Ink),
        Fill(11, 11, 9, 9, 2, Ink),
    ],
    "Zen" => &[
        Fill(1, 3, 18, 3, 1, Ink),
        Fill(1, 9, 12, 3, 1, Ink),
        Fill(1, 15, 18, 3, 1, Ink),
    ],
    "Cascade" => &[
        Fill(1, 7, 4, 12, 2, Ink),
        Fill(8, 1, 4, 18, 2, Ink),
        Fill(15, 4, 4, 15, 2, Ink),
    ],
    "Summit" => &[
        Line(1, 17, 10, 2, Ink),
        Line(10, 2, 19, 17, Ink),
        Line(6, 17, 10, 10, Ink),
        Line(10, 10, 14, 17, Ink),
    ],
    "Beacon" => &[
        Line(2, 10, 10, 3, Ink),
        Line(10, 3, 18, 10, Ink),
        Line(2, 17, 10, 10, Ink),
        Line(10, 10, 18, 17, Ink),
    ],
    "Portal" => &[
        Outline(2, 1, 16, 18, 4, Ink),
        Fill(6, 5, 8, 10, 2, Ink),
    ],
    "Facet" => &[
        Line(1, 10, 10, 1, Ink),
        Line(10, 1, 19, 10, Ink),
        Line(19, 10, 10, 19, Ink),
        Line(10, 19, 1, 10, Ink),
        Fill(8, 8, 4, 4, 1, Ink),
    ],
    "Command" => &[
        Line(2, 4, 8, 10, Ink),
        Line(8, 10, 2, 16, Ink),
        Fill(10, 15, 9, 2, 1, Ink),
    ],
    "Cross" => &[
        Fill(8, 1, 4, 18, 2, Ink),
        Fill(1, 8, 18, 4, 2, Ink),
        Fill(15, 1, 4, 4, 2, Ink),
    ],
    "Nord" => &[
        Line(3, 18, 3, 2, Ink),
        Line(3, 2, 17, 18, Ink),
        Line(17, 18, 17, 2, Ink),
        Line(9, 2, 17, 2, Ink),
        Line(3, 18, 11, 18, Ink),
    ],
    "Pulse" => &[
        Line(1, 11, 5, 11, Ink),
        Line(5, 11, 8, 3, Ink),
        Line(8, 3, 12, 17, Ink),
        Line(12, 17, 15, 9, Ink),
        Line(15, 9, 19, 9, Ink),
    ],
}

pub(crate) fn selected(v: &mut View, r: Rect, cfg: &crate::settings::Settings) {
    if let Some(image) = &cfg.start_picture {
        v.photo(r, image.clone(), 0., 1., 0.5);
    } else {
        draw(v, r, cfg.text("startIcon"));
    }
}

pub(crate) fn draw(v: &mut View, r: Rect, name: &str) {
    let shapes = match name {
        "Glass" => return v.glass_mark(r),
        "Linux" => return v.activities_mark(r),
        "Applications" => return v.icon(r, '\u{E8A9}', r.width, v.ink),
        "Search" => return v.icon(r, '\u{E721}', r.width, v.ink),
        _ => parts(name),
    };
    if shapes.is_empty() {
        v.windows_mark(r);
        return;
    }
    let unit = r.width / 20.;
    let scale = |x: u8| f32::from(x) * unit;
    let rect = |x, y, w, h| r.at(scale(x), scale(y), scale(w), scale(h));
    let ink = v.ink;
    let color = |tone| match tone {
        Ink | Soft => ink,
        Red => 0xf35325,
        Green => 0x81bc06,
        Blue => 0x05a6f0,
        Gold => 0xffba08,
    };
    for &shape in shapes {
        match shape {
            Fill(x, y, w, h, radius, tone) => v.rect(
                rect(x, y, w, h),
                scale(radius),
                color(tone),
                if matches!(tone, Soft) { 0.79 } else { 1. },
            ),
            Outline(x, y, w, h, radius, tone) => {
                v.outline(rect(x, y, w, h), scale(radius), color(tone), 1., 2. * unit)
            }
            Line(x, y, u, t, tone) => v.line(
                r.x + scale(x),
                r.y + scale(y),
                r.x + scale(u),
                r.y + scale(t),
                2. * unit,
                color(tone),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_changes_never_recolour_the_start_art() {
        for &name in NAMES {
            let mut v = View::new(100., 100., (0., 0.), false);
            let r = Rect::new(0., 0., 24., 24.);
            for (ink, accent) in [(0xffffff, 0xff0000), (0xffffff, 0x00ff00), (0, 0x00ff00)] {
                v.ink = ink;
                v.accent = accent;
                v.layer(name, r);
                draw(&mut v, r, name);
            }
            assert!(v.layers[0].items == v.layers[1].items, "{name}");
            assert_eq!(
                v.layers[1].items == v.layers[2].items,
                matches!(name, "Windows" | "Classic"),
                "{name}"
            );
        }
    }

    #[test]
    fn every_start_mark_has_distinct_art() {
        assert_eq!(NAMES.len(), 25);
        let mut v = View::new(100., 100., (0., 0.), false);
        let r = Rect::new(0., 0., 20., 20.);
        for (i, &name) in NAMES.iter().enumerate() {
            v.layer(name, r);
            draw(&mut v, r, name);
            let mark = &v.layers[i].items;
            assert!(!mark.is_empty());
            assert!(v.layers[..i].iter().all(|l| l.items != *mark), "{name}");
        }
    }
}
