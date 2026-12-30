//! Inactive themes store only edited appearance fields.
use super::{Control, Settings, colours, control};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) const NAMES: &[&str] = &[
    "Dark",
    "Light",
    "System",
    "Afterglow",
    "Mac",
    "Linux",
    "Drive",
    "Minimalist",
    "Clean",
    "Modern",
    "Frosted",
    "Metro",
];

pub(super) struct Design {
    pub name: &'static str,
    pub surface: u32,
    pub accent: u32,
    dimensions: [i32; 10],
}

// The settings schema still owns all ranges.
const DIMENSIONS: [&str; 10] = [
    "size", "iconSize", "slot", "radius", "edge", "zoom", "tint", "blur", "shadow", "spacing",
];

pub(super) fn design(name: &str) -> Option<&'static Design> {
    const DESIGNS: [Design; 8] = [
        Design {
            name: "Frosted",
            surface: 0xe1eaf7,
            accent: 0x639ff5,
            dimensions: [72, 38, 57, 21, 16, 133, 63, 44, 42, 14],
        },
        Design {
            name: "Metro",
            surface: 0xa4dcf3,
            accent: 0x2385ec,
            dimensions: [70, 38, 61, 12, 12, 121, 63, 36, 26, 6],
        },
        Design {
            name: "Mac",
            surface: 0xf2f4f9,
            accent: 0x77baff,
            dimensions: [72, 44, 58, 21, 14, 145, 48, 32, 66, 9],
        },
        Design {
            name: "Linux",
            surface: 0x1f1e21,
            accent: 0xff743a,
            dimensions: [58, 34, 52, 12, 12, 120, 88, 14, 38, 6],
        },
        Design {
            name: "Drive",
            surface: 0x10171e,
            accent: 0x7aeee6,
            dimensions: [70, 32, 52, 23, 19, 124, 83, 32, 68, 0],
        },
        Design {
            name: "Minimalist",
            surface: 0xf8f6f0,
            accent: 0x98724b,
            dimensions: [46, 23, 40, 9, 12, 116, 95, 0, 0, 4],
        },
        Design {
            name: "Clean",
            surface: 0xfbfdff,
            accent: 0x4e91ee,
            dimensions: [56, 28, 46, 14, 18, 124, 90, 12, 36, 9],
        },
        Design {
            name: "Modern",
            surface: 0x151a32,
            accent: 0x80c5ff,
            dimensions: [54, 26, 44, 9, 0, 129, 74, 38, 35, 6],
        },
    ];
    DESIGNS.iter().find(|d| d.name == name)
}

pub(super) fn default_number(theme: &str, key: &str) -> i32 {
    if let Some(design) = design(theme)
        && let Some(index) = DIMENSIONS.iter().position(|&field| field == key)
    {
        return design.dimensions[index];
    }
    if theme == "Afterglow" {
        match key {
            "tint" => return 89,
            "spacing" => return 7,
            "padding" => return 13,
            "radius" => return 36,
            "iconSize" => return 24,
            "slot" => return 35,
            "shadow" => return 58,
            _ => {}
        }
    }
    match control(key) {
        Some(Control::Range(_, _, default)) => default,
        _ => 0,
    }
}

pub(super) fn appearance_key(key: &str) -> bool {
    DIMENSIONS.contains(&key)
        || colours::OVERRIDES.contains(&key)
        || key.starts_with("pillColor.")
        || matches!(
            key,
            "accent"
                | "palette"
                | "themeMode"
                | "background"
                | "floating"
                | "reserve"
                | "hide"
                | "stripEnabled"
                | "stripColor"
                | "stripTint"
                | "stripBlur"
                | "startIcon"
                | "mono"
                | "padding"
                | "equal"
                | "pillHeight"
                | "pillWidth"
                | "uniform"
                | "units"
                | "align"
                | "position"
                | "menuEdge"
        )
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Appearance {
    pub(super) values: BTreeMap<String, Value>,
    pub(super) opacity: BTreeMap<String, u8>,
}

impl Settings {
    pub(super) fn select_theme(&mut self, next: &str) {
        let name = self.text("theme");
        if name == next {
            return;
        }
        let previous = name.to_owned();
        let current = Appearance {
            values: self
                .values
                .extract_if(.., |key, _| appearance_key(key))
                .collect(),
            opacity: std::mem::take(&mut self.pill_opacity),
        };
        let mut restored = self.appearances.remove(next).unwrap_or_else(|| {
            // Earlier versions inherited explicit colour edits on first selecting Afterglow.
            let mut profile = Appearance::default();
            if next == "Afterglow" && matches!(previous.as_str(), "Dark" | "Light" | "System") {
                for key in std::iter::once("accent").chain(colours::OVERRIDES.iter().copied()) {
                    if let Some(value) = current.values.get(key) {
                        profile.values.insert(key.into(), value.clone());
                    }
                }
            }
            profile
        });
        if previous == "Afterglow" || !current.values.is_empty() || !current.opacity.is_empty() {
            self.appearances.insert(previous, current);
        }
        self.values.append(&mut restored.values);
        self.pill_opacity = restored.opacity;
    }

    pub(super) fn remove_pill_appearance(&mut self, id: &str) {
        let colour = format!("pillColor.{id}");
        self.pill_opacity.remove(id);
        self.values.remove(&colour);
        for profile in self.appearances.values_mut() {
            profile.opacity.remove(id);
            profile.values.remove(&colour);
        }
    }

    pub(super) fn valid_appearances(&self) -> bool {
        self.appearances.iter().all(|(name, style)| {
            if name == self.text("theme") || !NAMES.contains(&name.as_str()) {
                return false;
            }
            if !style.values.iter().all(|(key, value)| {
                appearance_key(key)
                    && super::storage::valid_setting(key, value)
                    && key
                        .strip_prefix("pillColor.")
                        .is_none_or(|id| self.pill_name(id).is_some())
            }) || !style
                .opacity
                .iter()
                .all(|(id, &opacity)| self.pill_name(id).is_some() && opacity <= 100)
            {
                return false;
            }
            let value = |key: &str| {
                style
                    .values
                    .get(key)
                    .and_then(Value::as_i64)
                    .map_or_else(|| default_number(name, key), |n| n as i32)
            };
            value("iconSize") <= value("size") - 4
        })
    }
}
