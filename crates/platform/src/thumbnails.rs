//! DWM owns ordinary live previews. One opt-in dragged card can temporarily
//! display a GPU texture under its own composition transform.

pub(crate) mod hover;
mod rotation;

use crate::{
    composition::{Scene, popout_pivot},
    sources::{WindowOwner, window_owner},
};
use glass_ui::{
    motion::{
        ENTER_MS, EXIT_MS, PREVIEW_MS, TILT_MS, popup_progress, preview_frame, tilt_progress,
    },
    view::{Effect, Preview, Rect, View},
};
use std::{
    collections::{HashMap, hash_map::Entry},
    time::Instant,
};
use windows::Win32::{
    Foundation::{HWND, RECT, SIZE},
    Graphics::Dwm::{
        DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
        DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
        DwmUpdateThumbnailProperties,
    },
    UI::WindowsAndMessaging::{GetClientRect, IsIconic, IsWindowVisible},
};

pub(crate) const SWITCHER_MS: f32 = 84.;
const POPUP_START: f32 = 0.945;

/// Keep the two-axis movement of a preview, but start at nearly full size.
/// Both DWM and the compositor sample this function around the panel centre.
pub(crate) fn switcher_scale(phase: f32) -> (f32, f32) {
    let (start_x, start_y, _) = preview_frame(0.);
    let (x, y, _) = preview_frame(phase);
    let compress = |value: f32, start: f32| 1. - (1. - value) * (1. - POPUP_START) / (1. - start);
    (compress(x, start_x), compress(y, start_y))
}

#[derive(Clone, Copy, PartialEq)]
enum Surface {
    Switcher,
    Tip(isize),
}

#[derive(Clone, Copy)]
struct Clock {
    at: Instant,
    speed: f32,
}

impl Clock {
    fn elapsed(self, now: Instant) -> f32 {
        now.saturating_duration_since(self.at).as_secs_f32() * 1000. * self.speed
    }
}

/// Snapshot the owning visual before Scene drains the layer list. Its motion
/// runs in Windows composition, while DWM needs explicit client coordinates.
#[derive(Clone, Copy)]
pub(crate) struct Flow {
    surface: Surface,
    bounds: Rect,
    pivot: f32,
    pivot_x: f32,
    fluid: bool,
    duration: f32,
    clock: Clock,
    motion: bool,
    tilt: Option<f32>,
}

impl Flow {
    fn accepts(self, id: isize, clip: Rect) -> bool {
        id != 0
            && match self.surface {
                Surface::Switcher => true,
                // Only siblings inside this popup share its transform. The
                // drag ghost always owns exactly one source, even mid-transition.
                Surface::Tip(source) => {
                    id == source || (self.tilt.is_none() && clip == self.bounds)
                }
            }
    }

    pub(crate) fn from_view(view: &View) -> Option<Self> {
        view.layers.iter().rev().find_map(|layer| {
            let (key, quick, pivot, tilt) = match layer.effect {
                Effect::Popup { quick, pivot } => (layer.key.as_str(), quick, pivot, None),
                Effect::Preview { pivot_y, .. } => (layer.key.as_str(), false, pivot_y, None),
                Effect::Ghost { tilt } => (
                    layer.key.strip_prefix("drag:")?,
                    false,
                    0.5,
                    Some(tilt.clamp(-10., 10.)),
                ),
                _ => return None,
            };
            let surface = match key {
                "panel:switch" if tilt.is_none() => Surface::Switcher,
                _ => {
                    let id = key.strip_prefix("tip:")?.parse().ok()?;
                    view.previews.iter().find(|p| p.window == id)?;
                    Surface::Tip(id)
                }
            };
            let animate = view.motion && !view.calm;
            let opening = popout_pivot(layer, view.cursor, animate);
            let fluid = opening.is_some() || (animate && surface == Surface::Switcher);
            let (pivot_x, pivot) = opening.unwrap_or((0.5, pivot));
            Some(Self {
                surface,
                bounds: layer.bounds,
                pivot,
                pivot_x,
                fluid,
                duration: if surface == Surface::Switcher {
                    SWITCHER_MS
                } else if fluid {
                    PREVIEW_MS
                } else if quick {
                    84.
                } else {
                    ENTER_MS as f32
                },
                clock: Clock {
                    at: Instant::now(),
                    speed: view.speed,
                },
                motion: view.motion && view.speed.is_finite() && view.speed > 0.,
                tilt,
            })
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    zoom: f32,
    height: f32,
    alpha: f32,
}

impl Pose {
    const READY: Self = Self {
        zoom: 1.,
        height: 1.,
        alpha: 1.,
    };

    fn project(self, mut tile: Rect, flow: Flow) -> Rect {
        if self == Self::READY {
            return tile;
        }
        let r = flow.bounds;
        let x = r.x + r.width * flow.pivot_x;
        let y = r.y + r.height * flow.pivot;
        tile.x = x + (tile.x - x) * self.zoom;
        tile.y = y + (tile.y - y) * self.height;
        tile.width *= self.zoom;
        tile.height *= self.height;
        tile
    }
}

struct Entrance {
    flow: Flow,
    from: Pose,
    closed: Option<Instant>,
    start_angle: f32,
}

impl Entrance {
    fn next(previous: Option<Self>, flow: Flow, restoring: bool) -> Self {
        let framed = flow.surface == Surface::Switcher;
        let mut next = Self {
            flow,
            from: Pose {
                zoom: POPUP_START,
                height: POPUP_START,
                alpha: if framed { 1. } else { 0. },
            },
            closed: None,
            start_angle: 0.,
        };
        if let Some(goal) = flow.tilt {
            next.from = Pose::READY;
            if !flow.motion || restoring {
                next.start_angle = goal;
            } else if let Some(old) =
                previous.filter(|p| p.flow.surface == flow.surface && p.closed.is_none())
            {
                if old.flow.tilt == Some(goal) {
                    next.start_angle = old.start_angle;
                    next.flow.clock = old.flow.clock;
                } else {
                    next.start_angle = old.angle(flow.clock.at);
                }
            }
            return next;
        }
        if restoring || !flow.motion {
            next.from = Pose::READY;
            return next;
        }
        let Some(old) = previous.filter(|p| p.flow.surface == flow.surface) else {
            return next;
        };
        if let Some(at) = old.closed {
            if framed {
                return next;
            }
            // Only timing survives a dismissal. A rapid reopen can reverse
            // the popup without keeping any hidden thumbnail registered.
            let elapsed = Clock {
                at,
                speed: flow.clock.speed,
            }
            .elapsed(flow.clock.at);
            let t = elapsed / EXIT_MS as f32;
            if t < 1. {
                let pose = old.sample(at);
                next.flow.fluid = false;
                next.flow.duration = ENTER_MS as f32;
                next.from.zoom = pose.zoom + (0.95 - pose.zoom) * t;
                next.from.height = pose.height + (0.95 - pose.height) * t;
                next.from.alpha = pose.alpha * (1. - t);
            }
        } else {
            // Scrolling, filtering and press feedback already update tile
            // rectangles. None of them should restart the parent entrance.
            next.flow.clock = old.flow.clock;
            next.flow.fluid = old.flow.fluid;
            next.flow.duration = old.flow.duration;
            next.from = old.from;
        }
        next
    }

    fn sample(&self, now: Instant) -> Pose {
        if self.from == Pose::READY {
            return Pose::READY;
        }
        let phase = self.flow.clock.elapsed(now) / self.flow.duration;
        if self.flow.fluid {
            let (zoom, height, alpha) = if self.flow.surface == Surface::Switcher {
                let (x, y) = switcher_scale(phase);
                (x, y, 1.)
            } else {
                preview_frame(phase)
            };
            return Pose {
                zoom,
                height,
                alpha,
            };
        }
        let t = popup_progress(phase);
        Pose {
            zoom: 1. - (1. - self.from.zoom) * (1. - t),
            height: 1. - (1. - self.from.height) * (1. - t),
            alpha: 1. - (1. - self.from.alpha) * (1. - t),
        }
    }

    fn angle(&self, now: Instant) -> f32 {
        let Some(goal) = self.flow.tilt else {
            return 0.;
        };
        // The CSS rotation has a fixed duration independent of playback speed.
        let ms = now
            .saturating_duration_since(self.flow.clock.at)
            .as_secs_f32()
            * 1000.;
        if self.start_angle == goal || ms >= TILT_MS as f32 {
            return goal;
        }
        self.start_angle + (goal - self.start_angle) * tilt_progress(ms / TILT_MS as f32)
    }
}

#[derive(Default)]
pub(crate) struct Thumbnails {
    host: HWND,
    scale: f32,
    entrance: Option<Entrance>,
    animating: bool,
    tiles: HashMap<isize, Thumbnail>,
    rotation: rotation::Rotation,
}

struct Thumbnail {
    handle: isize,
    hover: Option<Box<hover::Plane>>,
    owner: WindowOwner,
    bounds: Rect,
    clip: Rect,
    source: Option<(SIZE, Instant)>,
    destination: Option<(RECT, RECT, u8)>,
    visible: bool,
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        // SAFETY: Exactly one Thumbnail owns each successful registration.
        // DWM may have already invalidated it when a source window closed.
        let _ = unsafe { DwmUnregisterThumbnail(self.handle) };
    }
}

impl Thumbnails {
    /// Call on the host window thread with the complete visible preview list.
    pub(crate) fn update(
        &mut self,
        host: HWND,
        scale: f32,
        previews: &[Preview],
        flow: Option<Flow>,
    ) {
        self.update_in_scene(host, scale, previews, flow, None);
    }

    pub(crate) fn update_in_scene(
        &mut self,
        host: HWND,
        scale: f32,
        previews: &[Preview],
        flow: Option<Flow>,
        scene: Option<&Scene>,
    ) {
        if host != self.host {
            *self = Self {
                host,
                ..Self::default()
            };
        }
        self.animating = false;
        let Some(mut flow) = flow.filter(|_| scale.is_finite() && scale > 0.) else {
            self.rotation = rotation::Rotation::default();
            if let Some(old) = &mut self.entrance {
                old.closed.get_or_insert_with(Instant::now);
            }
            self.tiles.clear();
            return;
        };
        let restoring = self.scale > 0.
            && (self.scale != scale
                || self
                    .entrance
                    .as_ref()
                    .is_some_and(|e| e.flow.motion != flow.motion));
        self.scale = scale;
        // DWM registrations cannot be retargeted. A dragged preview uses
        // the main scene again, as does the switcher.
        let separate = hover::enabled(host, flow);
        if self.entrance.as_ref().is_some_and(|old| {
            old.flow.surface != flow.surface || old.flow.tilt.is_some() != flow.tilt.is_some()
        }) {
            self.tiles.clear();
        }
        // Scene::render submits the scale animation after painting the panel.
        // Don't count that paint time against the short opening of live tiles.
        if flow.surface == Surface::Switcher {
            flow.clock.at = Instant::now();
        }
        self.entrance = Some(Entrance::next(self.entrance.take(), flow, restoring));

        for &Preview {
            window: id,
            bounds,
            owner: expected,
            clip,
        } in previews
        {
            if !flow.accepts(id, clip) {
                continue;
            }
            let source = HWND(id as *mut _);
            let tile = match self.tiles.entry(id) {
                Entry::Occupied(entry) if entry.get().owner.identity() != expected => {
                    entry.remove();
                    continue;
                }
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let Some(owner) = window_owner(source).filter(|o| o.identity() == expected)
                    else {
                        crate::diagnostics::record("thumbnail.owner_changed", 0);
                        continue;
                    };
                    let mut hover = separate.then(|| hover::Plane::new(host)).flatten();
                    let destination = hover.as_ref().map_or(host, |plane| plane.hwnd());
                    // SAFETY: DWM validates the destination and foreign top-level
                    // source. Ownership transfers directly into the map on success.
                    let handle = match unsafe { DwmRegisterThumbnail(destination, source) } {
                        Ok(handle) => handle,
                        Err(err) => {
                            crate::diagnostics::record(
                                "thumbnail.register_error",
                                err.code().0.into(),
                            );
                            if hover.take().is_none() {
                                continue;
                            }
                            // SAFETY: Fall back to our original top-level host.
                            let Ok(handle) = (unsafe { DwmRegisterThumbnail(host, source) }) else {
                                continue;
                            };
                            handle
                        }
                    };
                    if matches!(flow.surface, Surface::Tip(_)) {
                        // SAFETY: Read-only source state, used only for trial diagnostics.
                        let minimized = unsafe { IsIconic(source) }.as_bool();
                        crate::diagnostics::record(
                            if minimized {
                                "thumbnail.minimized"
                            } else {
                                "thumbnail.registered"
                            },
                            i64::from(hover.is_some()),
                        );
                    }
                    entry.insert(Thumbnail {
                        handle,
                        hover,
                        owner,
                        bounds,
                        clip,
                        source: None,
                        destination: None,
                        visible: false,
                    })
                }
            };
            tile.bounds = bounds;
            tile.clip = clip;
            tile.visible = true;
        }
        self.tiles
            .retain(|_, tile| std::mem::take(&mut tile.visible));
        self.rotation.prepare(scene, host, flow, &self.tiles, scale);
        self.tick();
    }

    pub(crate) fn animating(&self) -> bool {
        self.animating
    }

    /// Advance all registrations from a single frame time without repainting
    /// Glass or changing its current hit regions.
    pub(crate) fn tick(&mut self) {
        self.animating = false;
        let Some(entrance) = &self.entrance else {
            return;
        };
        if self.tiles.is_empty() {
            return;
        }
        let mut client = RECT::default();
        // SAFETY: The host is borrowed. GetClientRect writes only to the local
        // rectangle and returns an error if the destination has disappeared.
        if unsafe {
            IsIconic(self.host).as_bool()
                || !IsWindowVisible(self.host).as_bool()
                || GetClientRect(self.host, &mut client).is_err()
        } {
            self.tiles.clear();
            self.rotation = rotation::Rotation::default();
            self.entrance = None;
            return;
        }
        let now = Instant::now();
        let pose = entrance.sample(now);
        let angle = entrance.angle(now);
        let dragging = entrance.flow.tilt.is_some();
        let opacity = if dragging {
            242
        } else {
            (pose.alpha * 255.).round() as u8
        };
        // Only a sheet rising from a bar edge has a shoulder to crop.
        let crop = if entrance.flow.fluid
            && entrance.flow.surface != Surface::Switcher
            && pose != Pose::READY
        {
            glass_ui::motion::preview_shoulder(
                entrance.flow.clock.elapsed(now) / entrance.flow.duration,
            )
        } else {
            0.
        };
        self.tiles.retain(|&id, tile| {
            // Re-check after registration and on every tick. A recycled HWND
            // or a newly hidden source must never inherit an earlier tile.
            if window_owner(HWND(id as *mut _)) != Some(tile.owner) {
                return false;
            }
            if self.rotation.present(self.host, id, now) {
                return tile.hide();
            }
            let mut clip = pose.project(tile.clip, entrance.flow);
            if entrance.flow.pivot > 0. {
                clip.y += clip.height * crop;
            }
            clip.height *= 1. - crop;
            tile.place(
                project_tile(
                    pose.project(tile.bounds, entrance.flow),
                    entrance.flow.bounds,
                    angle,
                ),
                self.scale,
                viewport(client, clip, self.scale),
                opacity,
                now,
            )
        });
        if self.tiles.is_empty() {
            self.rotation.cancel();
        }
        self.animating = !self.tiles.is_empty()
            && (self.rotation.active()
                || pose != Pose::READY
                || entrance.flow.tilt.is_some_and(|goal| angle != goal));
    }
}

impl Thumbnail {
    fn hide(&mut self) -> bool {
        if self.destination.take().is_none() {
            return true;
        }
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_VISIBLE,
            ..Default::default()
        };
        // SAFETY: Keep our registration for immediate fallback. The next place
        // always reapplies visibility and bounds, even if geometry is unchanged.
        unsafe { DwmUpdateThumbnailProperties(self.handle, &properties) }.is_ok()
    }

    fn place(&mut self, bounds: Rect, scale: f32, client: RECT, opacity: u8, now: Instant) -> bool {
        // Pixel updates are entirely DWM's job. Source dimensions are needed
        // only for aspect ratio and cropping, never once per video frame.
        let size = match self.source {
            Some((size, at)) if now.saturating_duration_since(at).as_millis() < 250 => size,
            _ => {
                // SAFETY: This object owns the registration. On failure the map
                // releases the handle rather than retaining a stale image.
                let size = match unsafe { DwmQueryThumbnailSourceSize(self.handle) } {
                    Ok(size) => size,
                    Err(err) => {
                        crate::diagnostics::record("thumbnail.size_error", err.code().0.into());
                        return false;
                    }
                };
                self.source = Some((size, now));
                size
            }
        };
        let Some((destination, source)) = fit(bounds, scale, client, size) else {
            return false;
        };
        if self.destination == Some((destination, source, opacity)) {
            return true;
        }
        let target = if let Some(plane) = self.hover.as_mut() {
            let Some(local) = plane.place(self.bounds, scale, destination) else {
                return false;
            };
            local
        } else {
            destination
        };
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_RECTSOURCE
                | DWM_TNP_VISIBLE
                | DWM_TNP_OPACITY,
            rcDestination: target,
            rcSource: source,
            fVisible: (opacity > 0).into(),
            opacity,
            ..Default::default()
        };
        // SAFETY: DWM copies the properties during this call. No pointer escapes.
        if let Err(err) = unsafe { DwmUpdateThumbnailProperties(self.handle, &properties) } {
            crate::diagnostics::record("thumbnail.update_error", err.code().0.into());
            return false;
        }
        if self.hover.is_some()
            && opacity > 0
            && self.destination.is_none_or(|(_, _, old)| old == 0)
        {
            crate::diagnostics::record("thumbnail.submitted", 1);
        }
        self.destination = Some((destination, source, opacity));
        true
    }
}

/// DWM accepts axis-aligned rectangles. Keep the live content inside the
/// animated card at every angle without reading or copying any source pixels.
fn project_tile(tile: Rect, card: Rect, degrees: f32) -> Rect {
    if degrees == 0. || tile.width <= 0. || tile.height <= 0. {
        return tile;
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let cx = card.x + card.width * 0.5;
    let cy = card.y + card.height * 0.5;
    let dx = tile.x + tile.width * 0.5 - cx;
    let dy = tile.y + tile.height * 0.5 - cy;
    let aspect = tile.width / tile.height;
    let factor = (cos + sin.abs() * aspect.max(aspect.recip())).recip();
    let width = tile.width * factor;
    let height = tile.height * factor;
    Rect::new(
        cx + cos * dx - sin * dy - width * 0.5,
        cy + sin * dx + cos * dy - height * 0.5,
        width,
        height,
    )
}

fn viewport(client: RECT, clip: Rect, scale: f32) -> RECT {
    RECT {
        left: client.left.max((clip.x * scale).ceil() as i32),
        top: client.top.max((clip.y * scale).ceil() as i32),
        right: client
            .right
            .min(((clip.x + clip.width) * scale).floor() as i32),
        bottom: client
            .bottom
            .min(((clip.y + clip.height) * scale).floor() as i32),
    }
}

fn fit(bounds: Rect, scale: f32, client: RECT, source: SIZE) -> Option<(RECT, RECT)> {
    let edges = [
        bounds.x,
        bounds.y,
        bounds.x + bounds.width,
        bounds.y + bounds.height,
    ];
    if !edges.iter().all(|edge| edge.is_finite()) || source.cx <= 0 || source.cy <= 0 {
        return None;
    }
    let [x, y, right, bottom] = edges.map(|value| (value * scale).round() as i32);
    let width = right.checked_sub(x)?;
    let height = bottom.checked_sub(y)?;
    if width <= 0 || height <= 0 {
        return None;
    }

    let ratio = (width as f64 / source.cx as f64).min(height as f64 / source.cy as f64);
    let w = ((source.cx as f64 * ratio).round() as i32).clamp(1, width);
    let h = ((source.cy as f64 * ratio).round() as i32).clamp(1, height);
    // Letterbox first. If the ghost leaves the desktop, crop the corresponding
    // portion of the source instead of shrinking it into the remaining space.
    let left = x + (width - w) / 2;
    let top = y + (height - h) / 2;
    let dest = RECT {
        left: left.max(client.left),
        top: top.max(client.top),
        right: (left + w).min(client.right),
        bottom: (top + h).min(client.bottom),
    };
    if dest.left >= dest.right || dest.top >= dest.bottom {
        return None;
    }
    let floor =
        |n: i32, size: i32, span: i32| (i64::from(n) * i64::from(size) / i64::from(span)) as i32;
    let crop = RECT {
        left: floor(dest.left - left, source.cx, w),
        top: floor(dest.top - top, source.cy, h),
        right: source.cx - floor(left + w - dest.right, source.cx, w),
        bottom: source.cy - floor(top + h - dest.bottom, source.cy, h),
    };
    Some((dest, crop))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const CLIENT: RECT = RECT {
        left: 0,
        top: 0,
        right: 800,
        bottom: 600,
    };

    fn switcher() -> Flow {
        let mut view = View::new(800., 600., (-1., -1.), true);
        view.layer("panel:switch", Rect::new(100., 100., 600., 400.));
        view.effect(Effect::Popup {
            quick: true,
            pivot: 0.5,
        });
        view.layer("switch:selection", Rect::new(110., 180., 200., 130.));
        view.effect(Effect::Selection);
        Flow::from_view(&view).unwrap()
    }

    #[test]
    fn switcher_is_live_on_the_first_frame_while_scaling_around_its_centre() {
        let flow = switcher();
        let start = flow.clock.at;
        let entrance = Entrance::next(None, flow, false);
        let tile = Rect::new(200., 200., 100., 50.);
        let opening = entrance.sample(start);
        let initial = opening.project(tile, flow);
        assert_eq!(opening.alpha, 1.);
        assert!((initial.x - 211.).abs() < 0.001);
        assert!((initial.y - 205.5).abs() < 0.001);
        let halfway = entrance.sample(start + Duration::from_millis(42));
        assert_eq!(halfway.alpha, 1.);
        assert!(halfway.zoom > opening.zoom && halfway.zoom < 1.);
        assert!(halfway.project(tile, flow).y < initial.y);
        assert_eq!(
            entrance.sample(start + Duration::from_millis(85)),
            Pose::READY
        );
    }

    #[test]
    fn switcher_uses_the_preview_crest_without_fading_or_moving_the_centre() {
        let mut flow = switcher();
        assert!(flow.fluid);
        assert_eq!(flow.duration, 84.);
        for speed in [0.72, 1., 1.4] {
            flow.clock.speed = speed;
            let opening = Entrance::next(None, flow, false);
            let mut crest = 0f32;
            for frame in 0..=84 {
                let ms = frame as f32 / speed;
                let pose = opening.sample(flow.clock.at + Duration::from_secs_f32(ms / 1000.));
                let (x, y) = switcher_scale(frame as f32 / 84.);
                assert!((pose.zoom - x).abs() < 0.00001);
                assert!((pose.height - y).abs() < 0.00001);
                assert_eq!(pose.alpha, 1.);
                let panel = pose.project(flow.bounds, flow);
                assert!((panel.x + panel.width * 0.5 - 400.).abs() < 0.001);
                assert!((panel.y + panel.height * 0.5 - 300.).abs() < 0.001);
                crest = crest.max(pose.height);
            }
            assert!(crest > 1. && crest < 1.005);
        }
    }

    #[test]
    fn calm_switcher_keeps_its_uniform_zoom_and_full_opacity() {
        let mut view = View::new(800., 600., (10., 20.), true);
        view.calm = true;
        view.layer("panel:switch", Rect::new(100., 100., 600., 400.));
        view.effect(Effect::Popup {
            quick: true,
            pivot: 0.5,
        });
        let flow = Flow::from_view(&view).unwrap();
        assert!(!flow.fluid);
        let ui = Entrance::next(None, flow, false);
        let pose = ui.sample(flow.clock.at + Duration::from_millis(42));
        assert_eq!(pose.zoom, pose.height);
        assert_eq!(pose.alpha, 1.);
    }

    #[test]
    fn only_the_matching_tip_owns_a_preview_and_it_has_no_page_animation() {
        let mut view = View::new(800., 600., (-1., -1.), true);
        let bounds = Rect::new(100., 200., 300., 200.);
        view.layer("tip:7", bounds);
        view.effect(Effect::Popup {
            quick: false,
            pivot: 1.,
        });
        view.previews.push(Preview {
            window: 8,
            owner: 9,
            bounds,
            clip: bounds,
        });
        assert!(Flow::from_view(&view).is_none());
        view.previews[0].window = 7;
        view.speed = 1.4;
        let moving = Flow::from_view(&view).unwrap();
        assert!(moving.fluid);
        assert_eq!(moving.duration, PREVIEW_MS);
        assert_eq!((moving.pivot_x, moving.pivot), (0.5, 1.));
        view.calm = true;
        let flow = Flow::from_view(&view).unwrap();
        assert!(!flow.fluid);
        assert!(flow.accepts(7, bounds));
        assert!(flow.accepts(8, bounds));
        assert!(!flow.accepts(8, bounds.inset(1.)));
        assert!(!flow.accepts(0, bounds));
        let drag = Flow {
            tilt: Some(3.),
            ..flow
        };
        assert!(drag.accepts(7, bounds));
        assert!(!drag.accepts(8, bounds));
        let start = flow.clock.at;
        let tip = Entrance::next(None, flow, false);
        let initial = tip.sample(start);
        assert_eq!(initial.alpha, 0.);
        assert!((initial.project(bounds, flow).y - 211.).abs() < 0.001);
        let partial = tip.sample(start + Duration::from_millis(50));
        assert!(partial.alpha > 0.5 && partial.alpha < 1.);
        assert_eq!(tip.sample(start + Duration::from_millis(101)), Pose::READY);
    }

    #[test]
    fn fluid_group_projects_around_its_icon_and_survives_a_quick_return() {
        for top in [false, true] {
            let mut v = View::new(1200., 800., (0., 0.), true);
            let bounds = Rect::new(5., 240., 790., 200.);
            let anchor = Rect::new(35., if top { 180. } else { 452. }, 40., 44.);
            v.layer("tip:7", bounds);
            v.preview_motion(bounds, anchor);
            v.previews.push(Preview {
                window: 7,
                owner: 9,
                bounds,
                clip: bounds,
            });
            let mut flow = Flow::from_view(&v).unwrap();
            assert!(flow.accepts(8, bounds));
            let start = flow.clock.at;
            let mut opening = Entrance::next(None, flow, false);
            let mut crest = 0_f32;
            for ms in 0..=PREVIEW_MS as u64 {
                let pose = opening.sample(start + Duration::from_millis(ms));
                let card = pose.project(bounds, flow);
                let fixed_y = if top { card.y } else { card.y + card.height };
                assert!((fixed_y - if top { 240. } else { 440. }).abs() < 0.001);
                assert!((card.x + 50. * pose.zoom - 55.).abs() < 0.001);
                crest = crest.max(card.height);
            }
            assert!(crest > 200. && crest < 206.);
            assert_eq!(
                opening.sample(start + Duration::from_millis(PREVIEW_MS as u64)),
                Pose::READY
            );
            let at = start + Duration::from_millis(58);
            let before = opening.sample(at);
            opening.closed = Some(at);
            flow.clock.at = at;
            let resumed = Entrance::next(Some(opening), flow, false);
            assert_eq!(resumed.sample(at), before);
            assert_eq!(resumed.sample(at + Duration::from_millis(140)), Pose::READY);
        }
    }

    #[test]
    fn switcher_movement_and_filtering_do_not_restart_the_entrance() {
        let mut flow = switcher();
        let old = Entrance::next(None, flow, false);
        flow.clock.at += Duration::from_millis(60);
        flow.bounds.x += 28.;
        let before = old.sample(flow.clock.at);
        let moved = Entrance::next(Some(old), flow, false);
        assert_eq!(moved.sample(flow.clock.at), before);
        flow.clock.at += Duration::from_millis(200);
        let page = Entrance::next(Some(moved), flow, false);
        assert_eq!(page.sample(flow.clock.at), Pose::READY);
        assert_eq!(
            Entrance::next(None, flow, true).sample(flow.clock.at),
            Pose::READY
        );
        flow.motion = false;
        assert_eq!(
            Entrance::next(None, flow, false).sample(flow.clock.at),
            Pose::READY
        );
    }

    #[test]
    fn rapid_reopen_reverses_the_visual_only() {
        let mut flow = switcher();
        flow.surface = Surface::Tip(7);
        let mut old = Entrance::next(None, flow, false);
        flow.clock.at += Duration::from_millis(250);
        old.closed = Some(flow.clock.at);
        flow.clock.at += Duration::from_millis(56);
        let reopened = Entrance::next(Some(old), flow, false);
        let pose = reopened.sample(flow.clock.at);
        assert!((pose.alpha - 0.5).abs() < 0.001);
        assert!((pose.zoom - 0.975).abs() < 0.001);
        flow.surface = Surface::Switcher;
        let mut old = Entrance::next(None, flow, false);
        old.closed = Some(flow.clock.at);
        let instant = Entrance::next(Some(old), flow, false);
        assert_eq!(instant.sample(flow.clock.at).alpha, 1.);
    }

    #[test]
    fn partially_scrolled_tile_crops_live_pixels_without_stretching() {
        let clip = viewport(CLIENT, Rect::new(0., 50., 800., 350.), 1.5);
        let tile = Rect::new(0., 0., 200., 100.);
        let source = SIZE { cx: 1920, cy: 960 };
        let (dest, crop) = fit(tile, 1.5, clip, source).unwrap();
        assert_eq!(
            (dest.left, dest.top, dest.right, dest.bottom),
            (0, 75, 300, 150)
        );
        assert_eq!(
            (crop.left, crop.top, crop.right, crop.bottom),
            (0, 480, 1920, 960)
        );
        assert!(fit(Rect::new(0., -50., 200., 100.), 1.5, clip, source).is_none());
    }

    #[test]
    fn dragging_moves_only_the_matching_live_tile_and_retargets_without_a_jump() {
        let mut view = View::new(800., 600., (0., 0.), true);
        let card = Rect::new(45., 120., 264., 190.);
        let tile = card.at(10., 41., 244., 138.);
        view.speed = 0.2;
        view.layer("tip:7", card);
        view.effect(Effect::Popup {
            quick: false,
            pivot: 0.5,
        });
        view.previews.push(Preview {
            window: 7,
            owner: 8,
            bounds: tile,
            clip: card,
        });
        view.layer("drag:tip:7", card);
        view.effect(Effect::Ghost { tilt: 23. });
        let mut flow = Flow::from_view(&view).unwrap();
        assert_eq!(flow.tilt, Some(10.));
        let start = flow.clock.at;
        let ghost = Entrance::next(None, flow, false);
        assert_eq!(ghost.sample(start), Pose::READY);
        assert_eq!(ghost.angle(start), 0.);
        assert_eq!(ghost.angle(start + Duration::from_millis(180)), 10.);
        flow.clock.at += Duration::from_millis(60);
        let partial = ghost.angle(flow.clock.at);
        assert!(partial > 0. && partial < 10.);
        flow.tilt = Some(-10.);
        let reversing = Entrance::next(Some(ghost), flow, false);
        assert_eq!(reversing.angle(flow.clock.at), partial);
        assert_eq!(
            reversing.angle(flow.clock.at + Duration::from_millis(181)),
            -10.
        );
        flow.motion = false;
        assert_eq!(Entrance::next(None, flow, false).angle(flow.clock.at), -10.);
        view.previews.clear();
        assert!(Flow::from_view(&view).is_none());
    }

    #[test]
    fn live_destination_stays_inside_the_rotated_card_slot() {
        let card = Rect::new(0., 0., 264., 190.);
        let tile = card.at(10., 41., 244., 138.);
        assert_eq!(project_tile(tile, card, 0.), tile);
        for degrees in [-10., -1., 1., 10.] {
            let p = project_tile(tile, card, degrees);
            let (sin, cos) = degrees.to_radians().sin_cos();
            for x in [p.x, p.x + p.width] {
                for y in [p.y, p.y + p.height] {
                    let local_x = 132. + cos * (x - 132.) + sin * (y - 95.);
                    let local_y = 95. - sin * (x - 132.) + cos * (y - 95.);
                    assert!(tile.inset(-0.01).contains(local_x, local_y));
                }
            }
        }
    }

    #[test]
    fn crossing_the_desktop_edge_crops_the_source_instead_of_squeezing_it() {
        let size = SIZE { cx: 400, cy: 200 };
        let (dest, src) = fit(Rect::new(-30., 550., 200., 100.), 1., CLIENT, size).unwrap();
        assert_eq!(
            dest,
            RECT {
                left: 0,
                top: 550,
                right: 170,
                bottom: 600
            }
        );
        assert_eq!(
            src,
            RECT {
                left: 60,
                top: 0,
                right: 400,
                bottom: 100
            }
        );
    }

    #[test]
    fn letterboxes_in_client_pixels_after_dpi_scaling() {
        let bounds = Rect::new(10.0, 20.0, 200.0, 100.0);
        let portrait = SIZE { cx: 100, cy: 200 };
        let wide = SIZE { cx: 300, cy: 100 };
        assert_eq!(
            fit(bounds, 1.5, CLIENT, portrait),
            Some((
                RECT {
                    left: 127,
                    top: 30,
                    right: 202,
                    bottom: 180
                },
                RECT {
                    left: 0,
                    top: 0,
                    right: 100,
                    bottom: 200
                }
            ))
        );
        assert_eq!(
            fit(bounds, 1.5, CLIENT, wide),
            Some((
                RECT {
                    left: 15,
                    top: 55,
                    right: 315,
                    bottom: 155
                },
                RECT {
                    left: 0,
                    top: 0,
                    right: 300,
                    bottom: 100
                }
            ))
        );
    }

    #[test]
    fn ignores_empty_sources_and_hidden_or_invalid_tiles() {
        let bounds = Rect::new(10.0, 20.0, 100.0, 100.0);
        let square = SIZE { cx: 100, cy: 100 };
        assert_eq!(fit(bounds, 1.0, CLIENT, SIZE::default()), None);
        assert_eq!(fit(Rect { x: 800.0, ..bounds }, 1.0, CLIENT, square), None);
        assert_eq!(
            fit(
                Rect {
                    y: f32::NAN,
                    ..bounds
                },
                1.0,
                CLIENT,
                square
            ),
            None
        );
        assert_eq!(
            fit(
                Rect {
                    width: 0.0,
                    ..bounds
                },
                1.0,
                CLIENT,
                square
            ),
            None
        );
    }
}
