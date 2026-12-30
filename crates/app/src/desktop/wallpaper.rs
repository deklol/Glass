//! One pending load for both wallpaper selection and the thumbnail grid.
//! A visible grid can retain at most the four local preset files.
use super::{Desktop, Picture};
use crate::settings::{PAGES, WALLPAPERS};
use std::{
    collections::BTreeMap,
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    thread,
};

type Preset = &'static str;
type Response = Result<Picture, String>;

struct Read {
    preset: Preset,
    result: Receiver<Response>,
}

impl Read {
    fn start(preset: Preset) -> Self {
        let (send, result) = sync_channel(1);
        // A failed spawn disconnects the receiver and surfaces on the next poll.
        let _ = thread::Builder::new()
            .name("Glass wallpaper".into())
            .spawn(move || {
                let _ = send.send(glass_platform::wallpaper::load(preset));
            });
        Self { preset, result }
    }
}

#[derive(Default)]
pub(super) struct Wallpapers {
    attempted: bool,
    shot: bool,
    requested: Option<Preset>,
    pending: Option<Read>,
    previews: BTreeMap<Preset, Option<Picture>>,
}

fn preset(name: &str) -> Option<Preset> {
    WALLPAPERS.iter().copied().find(|&p| p == name)
}

impl Wallpapers {
    fn request_once(&mut self, name: &str, needed: bool) {
        if needed && !self.attempted {
            self.requested
                .get_or_insert(preset(name).unwrap_or(WALLPAPERS[0]));
            self.attempted = true;
        }
    }

    pub fn busy(&self) -> bool {
        self.requested.is_some() || self.pending.is_some()
    }

    fn receive(&mut self) -> Option<(Preset, Response)> {
        let read = self.pending.as_ref()?;
        let result = match read.result.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("Wallpaper loader unavailable".into()),
        };
        let name = read.preset;
        self.pending = None;
        Some((name, result))
    }

    fn next(&self, gallery: bool) -> Option<Preset> {
        self.requested.or_else(|| {
            WALLPAPERS
                .iter()
                .copied()
                .find(|name| gallery && !self.previews.contains_key(name))
        })
    }

    fn accept(&mut self, name: Preset, response: Response, gallery: bool) -> Option<Response> {
        if gallery {
            self.previews.insert(name, response.as_ref().ok().cloned());
        }
        self.requested.take_if(|p| *p == name).map(|_| response)
    }
}

impl Desktop {
    pub(crate) fn sample_shot(&mut self) {
        if let Some(picture) = &self.wallpaper {
            match self.home.add_screenshot(picture.clone(), &self.time) {
                Ok(()) => self.show_shot(picture.clone()),
                Err(message) => self.banner(message),
            }
        } else {
            self.wallpapers.shot = true;
            self.wallpapers.requested =
                Some(preset(self.cfg.text("wallpaper")).unwrap_or(WALLPAPERS[0]));
            self.update_wallpaper();
        }
    }

    pub(crate) fn cancel_sample_shot(&mut self) {
        self.wallpapers.shot = false;
    }

    pub fn choose_wallpaper(&mut self, name: &str) {
        if let Some(name) = preset(name) {
            self.wallpapers.requested = Some(name);
            self.update_wallpaper();
        }
    }

    pub fn custom_wallpaper(&mut self, bytes: Picture) {
        // A late preset result may populate its thumbnail but cannot override Browse.
        self.wallpapers.requested = None;
        self.wallpapers.shot = false;
        self.custom_picture = true;
        self.wallpaper = Some(bytes);
    }

    pub fn wallpaper_option(&self, name: &str) -> Option<&Picture> {
        if !self.custom_picture && self.cfg.text("wallpaper") == name {
            self.wallpaper.as_ref()
        } else {
            self.wallpapers.previews.get(name)?.as_ref()
        }
    }

    pub(super) fn update_wallpaper(&mut self) -> bool {
        let searching = || {
            let query = self.query.trim().to_ascii_lowercase();
            !query.is_empty()
                && WALLPAPERS
                    .iter()
                    .any(|name| format!("{name}.jpg").to_ascii_lowercase().contains(&query))
        };
        let gallery = self.panel == "widget:wallpaper"
            || self.panel == "settings" && PAGES.get(self.page) == Some(&"Appearance")
            || !self.overlay && self.panel == "start" && self.cfg.enabled("files") && searching();
        let active = preset(self.cfg.text("wallpaper"));
        let needed =
            !self.overlay || gallery || self.needs_pill("wallpaper") || self.wallpapers.shot;
        let loader = &mut self.wallpapers;
        loader.request_once(self.cfg.text("wallpaper"), !self.custom_picture && needed);
        if !needed && !self.custom_picture && !loader.busy() {
            self.wallpaper = None;
            loader.attempted = false;
        }
        if !gallery {
            loader.previews.clear();
        } else if !self.custom_picture
            && let (Some(name), Some(bytes)) = (active, &self.wallpaper)
        {
            loader
                .previews
                .entry(name)
                .or_insert_with(|| Some(bytes.clone()));
        }
        let mut changed = false;
        let mut selection = None;
        if let Some((name, response)) = loader.receive() {
            changed = gallery;
            selection = loader
                .accept(name, response, gallery)
                .map(|result| (name, result));
        }
        if let Some(name) = loader.requested
            && let Some(Some(image)) = loader.previews.get(name)
        {
            loader.requested = None;
            selection = Some((name, Ok(image.clone())));
        }
        if loader.pending.is_none()
            && let Some(name) = loader.next(gallery)
        {
            loader.pending = Some(Read::start(name));
        }
        let Some((name, result)) = selection else {
            return changed;
        };
        match result {
            Ok(bytes) => {
                if active != Some(name) {
                    self.cfg.set_text("wallpaper", name);
                    self.changed = true;
                }
                self.custom_picture = false;
                self.wallpaper = Some(bytes);
                if std::mem::take(&mut self.wallpapers.shot) {
                    self.sample_shot();
                }
            }
            Err(message) => {
                if self.wallpaper.is_none() && name != WALLPAPERS[0] {
                    self.wallpapers.requested = Some(WALLPAPERS[0]);
                } else {
                    self.wallpapers.shot = false;
                }
                self.banner(message);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_does_not_repeat_failures_or_apply_stale_selection() {
        let mut loader = Wallpapers::default();
        loader.request_once("Glow", true);
        assert_eq!(loader.next(true), Some("Glow"));
        loader.requested = Some("Dawn");
        assert!(loader.accept("Glow", Ok([1u8].into()), true).is_none());
        assert_eq!(loader.next(false), Some("Dawn"));
        assert!(
            loader
                .accept("Dawn", Err("absent".into()), true)
                .unwrap()
                .is_err()
        );
        assert_eq!(loader.next(false), None);
        assert_eq!(loader.next(true), Some("Ronda"));
        assert!(loader.accept("Ronda", Err("absent".into()), true).is_none());
        assert_eq!(loader.next(true), Some("Bloom"));
    }

    #[test]
    fn cancelled_preset_read_cannot_override_a_custom_picture() {
        let mut loader = Wallpapers::default();
        loader.request_once("..", false);
        assert!(!loader.busy());
        loader.request_once("..", true);
        assert_eq!(loader.next(false), Some("Ronda"));
        loader.requested = None;
        assert!(loader.accept("Ronda", Ok([1u8].into()), false).is_none());
        assert!(loader.previews.is_empty());
        assert!(!loader.busy());
    }
}
