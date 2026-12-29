#![forbid(unsafe_code)]

pub mod interaction;
pub mod motion;
pub mod style;
mod transitions;
pub mod view;

#[derive(Debug, PartialEq)]
pub struct Meter {
    pub title: &'static str,
    pub icon: char,
    pub fraction: Option<f64>,
    pub summary: String,
    pub detail: String,
}

impl Meter {
    pub fn new(title: &'static str, icon: char) -> Self {
        Self {
            title,
            icon,
            fraction: None,
            summary: String::new(),
            detail: "Unavailable".into(),
        }
    }

    pub fn percent(&self) -> String {
        match self.fraction {
            Some(value) => format!("{}%", (value.clamp(0., 1.) * 100.).round() as u32),
            None => "—".into(),
        }
    }
}
