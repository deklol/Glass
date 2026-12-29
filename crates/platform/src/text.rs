use crate::drawing::Fonts;
use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::Entry},
};
use windows::{
    Win32::Graphics::DirectWrite::*,
    core::{PCWSTR, Result, w},
};

struct Face {
    format: IDWriteTextFormat,
    widths: HashMap<Box<str>, f32>,
}

struct Measure {
    factory: IDWriteFactory,
    family: PCWSTR,
    digits: IDWriteTypography,
    faces: HashMap<(u32, bool), Face>,
}

impl Measure {
    fn new() -> Result<Self> {
        // SAFETY: The factory and typography stay on this thread. Fonts selects
        // the same static family name as the painter, including its fallback.
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let digits = factory.CreateTypography()?;
            digits.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            })?;
            Ok(Self {
                family: Fonts::system(&factory).text,
                factory,
                digits,
                faces: HashMap::new(),
            })
        }
    }

    fn width(&mut self, text: &str, size: f32, strong: bool) -> Result<f32> {
        let key = (size.to_bits(), strong);
        if self.faces.len() >= 8 && !self.faces.contains_key(&key) {
            self.faces.clear();
        }
        // SAFETY: DirectWrite copies the UTF-16 slice and typography range.
        // Layouts are released here and never cached with their text.
        unsafe {
            let face = match self.faces.entry(key) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let weight = if strong {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    };
                    let format = self.factory.CreateTextFormat(
                        self.family,
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        w!("en-GB"),
                    )?;
                    format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    entry.insert(Face {
                        format,
                        widths: HashMap::new(),
                    })
                }
            };
            if let Some(&width) = face.widths.get(text) {
                return Ok(width);
            }
            let utf16: Vec<_> = text.encode_utf16().collect();
            let layout = self
                .factory
                .CreateTextLayout(&utf16, &face.format, 4096., 256.)?;
            if text.as_bytes().iter().any(u8::is_ascii_digit) {
                layout.SetTypography(
                    &self.digits,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: utf16.len() as u32,
                    },
                )?;
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            let width = metrics.width.min(4096.);
            if text.len() <= 96 {
                if face.widths.len() >= 16 {
                    face.widths.clear();
                }
                face.widths.insert(text.into(), width);
            }
            Ok(width)
        }
    }
}

/// Single-line label width in DIPs. Preserve fractional advances through layout.
pub fn text_width(text: &str, size: f32, strong: bool) -> f32 {
    if text.is_empty() || !size.is_finite() || size <= 0. {
        return 0.;
    }
    if text.len() > 16 * 1024 {
        return 4096.;
    }
    thread_local! {
        static MEASURE: RefCell<Option<Measure>> = RefCell::new(Measure::new().ok());
    }
    MEASURE
        .with(|cache| {
            cache
                .try_borrow_mut()
                .ok()?
                .as_mut()?
                .width(text, size, strong)
                .ok()
        })
        .unwrap_or_else(|| (text.chars().count() as f32 * size * 0.6).min(4096.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_labels_use_real_advances_and_tabular_digits() -> Result<()> {
        let mut measure = Measure::new()?;
        assert!(measure.width("WWW", 13., false)? > measure.width("iii", 13., false)?);
        let clock = measure.width("11:11", 13., true)?;
        assert!((clock - measure.width("00:00", 13., true)?).abs() < 0.01);
        assert_eq!(clock, measure.width("11:11", 13., true)?);
        Ok(())
    }

    #[test]
    fn changing_labels_and_scales_keep_the_cache_bounded() -> Result<()> {
        let mut measure = Measure::new()?;
        for size in 10..20 {
            measure.width("12 GB", size as f32, false)?;
        }
        for value in 0..50 {
            measure.width(&format!("{value}%"), 13., true)?;
        }
        measure.width(&"x".repeat(97), 13., true)?;
        assert!(measure.faces.len() <= 8);
        for face in measure.faces.values() {
            assert!(face.widths.len() <= 16);
            assert!(face.widths.keys().all(|key| key.len() <= 96));
        }
        Ok(())
    }
}
