//! The only capture path. While the pointer owns a real preview drag, one
//! frame pool feeds a thumbnail-sized child of the compositor's rotating card.

use super::{Flow, Scene, Surface, Thumbnail, fit};
use crate::{
    diagnostics::record,
    drawing::Painter,
    sources::{WindowOwner, current_window_owner, window_owner},
};
use glass_ui::view::Rect;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use windows::{
    Foundation::{Size, TypedEventHandler},
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXAlphaMode, DirectXPixelFormat},
        SizeInt32,
    },
    UI::Composition::{CompositionDrawingSurface, SpriteVisual},
    Win32::{
        Foundation::{
            E_ABORT, E_ACCESSDENIED, E_BOUNDS, E_NOINTERFACE, E_NOTIMPL, ERROR_TIMEOUT, HWND, RECT,
            SIZE,
        },
        System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop,
        UI::{
            Input::KeyboardAndMouse::{GetCapture, GetKeyState, VK_LBUTTON},
            WindowsAndMessaging::{IsIconic, IsWindowVisible},
        },
    },
    core::{Error, Result, factory},
};
use windows_numerics::{Vector2, Vector3};

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
const FIRST_FRAME: Duration = Duration::from_millis(500);

// One BGRA buffer. Leave very large sources on DWM, including after a resize.
fn destination(rect: RECT, size: SizeInt32) -> Result<RECT> {
    if !(1..=16384).contains(&size.Width)
        || !(1..=16384).contains(&size.Height)
        || size.Width * size.Height > 4096 * 2160
    {
        return Err(E_BOUNDS.into());
    }
    let bounds = RECT {
        right: rect.right - rect.left,
        bottom: rect.bottom - rect.top,
        ..Default::default()
    };
    let area = Rect::new(0., 0., bounds.right as f32, bounds.bottom as f32);
    let src = SIZE {
        cx: size.Width,
        cy: size.Height,
    };
    fit(area, 1., bounds, src)
        .map(|(dest, _)| dest)
        .ok_or_else(|| E_BOUNDS.into())
}

fn source(flow: Flow) -> Option<isize> {
    match flow.surface {
        Surface::Tip(id) if id != 0 && flow.motion && flow.tilt.is_some_and(f32::is_finite) => {
            Some(id)
        }
        _ => None,
    }
}

fn inset(card: Rect, tile: Rect, clip: Rect, scale: f32) -> Option<RECT> {
    let visible = tile.intersection(clip);
    let [x, y, w, h] =
        [tile.x - card.x, tile.y - card.y, tile.width, tile.height].map(|v| (v * scale).round());
    if visible.width <= 0.
        || visible.height <= 0.
        || !(1.0..=2048.0).contains(&w)
        || !(1.0..=2048.0).contains(&h)
        || !(0.0..=(card.width * scale).ceil() - w).contains(&x)
        || !(0.0..=(card.height * scale).ceil() - h).contains(&y)
    {
        return None;
    }
    Some(RECT {
        left: x as i32,
        top: y as i32,
        right: (x + w) as i32,
        bottom: (y + h) as i32,
    })
}

fn held(host: HWND, source: HWND) -> bool {
    // SAFETY: Read only this STA's current mouse capture and button state.
    // Neither window handle is owned. A minimised source stays on DWM.
    unsafe {
        GetCapture() == host
            && GetKeyState(VK_LBUTTON.0 as i32) < 0
            && IsWindowVisible(host).as_bool()
            && !IsIconic(host).as_bool()
            && !IsIconic(source).as_bool()
    }
}

fn failed(error: &Error) {
    record("rotation.failed", i64::from(error.code().0));
}

#[derive(Default)]
pub(super) struct Rotation {
    // A denied, interrupted or unsupported request is never retried on a move.
    attempted: bool,
    live: Option<Box<Capture>>,
}

impl Rotation {
    pub(super) fn active(&self) -> bool {
        self.live.is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.live = None;
    }

    pub(super) fn prepare(
        &mut self,
        scene: Option<&Scene>,
        host: HWND,
        flow: Flow,
        tiles: &HashMap<isize, Thumbnail>,
        scale: f32,
    ) {
        let (Some(scene), Some(id)) = (scene, source(flow)) else {
            *self = Self::default();
            return;
        };
        if self.attempted && self.live.is_none() {
            return;
        }
        self.attempted = true;
        let target = tiles.get(&id).and_then(|tile| {
            let (parent, painter) = scene.drag_target(id)?;
            let rect = inset(flow.bounds, tile.bounds, tile.clip, scale)?;
            Some((tile, parent, painter, rect))
        });
        let Some((tile, parent, painter, rect)) = target else {
            self.cancel();
            return;
        };
        let hwnd = HWND(id as *mut _);
        if let Some(live) = &self.live {
            if live.hwnd != hwnd
                || live.parent != *parent
                || live.rect != rect
                || live.owner != tile.owner
            {
                self.cancel();
            }
            return;
        }
        self.live = Capture::start(host, hwnd, tile.owner, parent, painter, rect)
            .inspect_err(failed)
            .ok()
            .map(Box::new);
    }

    pub(super) fn present(&mut self, host: HWND, id: isize, now: Instant) -> bool {
        let Some(live) = &mut self.live else {
            return false;
        };
        if live.hwnd.0 as isize == id
            && held(host, live.hwnd)
            && !live.signals.closed.load(Relaxed)
            && let Ok(visible) = live.advance(now).inspect_err(failed)
        {
            return visible;
        }
        self.cancel();
        false
    }
}

#[derive(Default)]
struct Signals {
    frame: AtomicBool,
    closed: AtomicBool,
}

impl Signals {
    fn frame_ready(&self, waiting: Option<Instant>, now: Instant) -> Result<bool> {
        if waiting.is_some_and(|at| now.saturating_duration_since(at) >= FIRST_FRAME) {
            return Err(ERROR_TIMEOUT.to_hresult().into());
        }
        Ok(self.frame.swap(false, Relaxed))
    }
}

struct Capture {
    hwnd: HWND,
    owner: WindowOwner,
    parent: SpriteVisual,
    visual: SpriteVisual,
    surface: CompositionDrawingSurface,
    rect: RECT,
    dest: RECT,
    device: IDirect3DDevice,
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    signals: Arc<Signals>,
    arrived: Option<i64>,
    closed: Option<i64>,
    waiting: Option<Instant>,
    started: bool,
}

impl Capture {
    fn start(
        host: HWND,
        hwnd: HWND,
        owner: WindowOwner,
        parent: &SpriteVisual,
        painter: &Painter,
        rect: RECT,
    ) -> Result<Self> {
        if !held(host, hwnd) || current_window_owner(hwnd) != Some(owner) {
            return Err(E_ACCESSDENIED.into());
        }
        if !painter.hardware() || !GraphicsCaptureSession::IsSupported()? {
            return Err(E_NOTIMPL.into());
        }
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY: The sole target is a verified, visible foreign window already
        // registered with DWM. Recheck the same owner before starting capture.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd) }?;
        let size = item.Size()?;
        let dest = destination(rect, size)?;
        let compositor = parent.Compositor()?;
        let visual = compositor.CreateSpriteVisual()?;
        let width = (rect.right - rect.left) as f32;
        let height = (rect.bottom - rect.top) as f32;
        let surface = painter.device.CreateDrawingSurface(
            Size {
                Width: width,
                Height: height,
            },
            FORMAT,
            DirectXAlphaMode::Premultiplied,
        )?;
        visual.SetOffset(Vector3::new(rect.left as f32, rect.top as f32, 0.))?;
        visual.SetSize(Vector2::new(width, height))?;
        visual.SetBrush(&compositor.CreateSurfaceBrushWithSurface(&surface)?)?;
        visual.SetIsVisible(false)?;

        // Create on the existing dispatcher. Callbacks retain no window, device
        // or frame. The host's per-display clock consumes only new frames.
        let device = painter.capture_device()?;
        let pool =
            Direct3D11CaptureFramePool::Create(&device, FORMAT, 1, size).inspect_err(|_| {
                let _ = device.Close();
            })?;
        let session = pool.CreateCaptureSession(&item).inspect_err(|_| {
            let _ = pool.Close();
            let _ = device.Close();
        })?;
        let mut live = Self {
            hwnd,
            owner,
            parent: parent.clone(),
            visual,
            surface,
            rect,
            dest,
            device,
            item,
            pool,
            session,
            size,
            signals: Arc::default(),
            arrived: None,
            closed: None,
            waiting: None,
            started: false,
        };
        live.session.SetIsCursorCaptureEnabled(false)?;
        // Older Windows builds do not expose multi-window capture at all.
        if let Err(error) = live.session.SetIncludeSecondaryWindows(false)
            && error.code() != E_NOINTERFACE
        {
            return Err(error);
        }
        let signals = live.signals.clone();
        live.closed = Some(live.item.Closed(&TypedEventHandler::new(move |_, _| {
            signals.closed.store(true, Relaxed);
            Ok(())
        }))?);
        let signals = live.signals.clone();
        live.arrived = Some(
            live.pool
                .FrameArrived(&TypedEventHandler::new(move |_, _| {
                    signals.frame.store(true, Relaxed);
                    Ok(())
                }))?,
        );
        parent.Children()?.InsertAtTop(&live.visual)?;
        if !held(host, hwnd)
            || window_owner(hwnd) != Some(owner)
            || live.signals.closed.load(Relaxed)
        {
            return Err(E_ABORT.into());
        }
        live.session.StartCapture()?;
        live.started = true;
        live.waiting = Some(Instant::now());
        record("rotation.start", 0);
        Ok(live)
    }

    fn advance(&mut self, now: Instant) -> Result<bool> {
        if !self.signals.frame_ready(self.waiting, now)? {
            return Ok(self.waiting.is_none());
        }
        let frame = self.pool.TryGetNextFrame()?;
        let result = frame.ContentSize().and_then(|size| {
            if size == self.size {
                let texture = frame.Surface()?;
                let desc = texture.Description()?;
                if desc.Format != FORMAT || desc.Width != size.Width || desc.Height != size.Height {
                    return Err(E_BOUNDS.into());
                }
                Painter::paint_preview(&self.surface, &texture, self.dest)?;
            }
            Ok(size)
        });
        // Return every frame before pool recreation, including on draw failure.
        frame.Close()?;
        drop(frame);
        let size = result?;
        if size != self.size {
            self.visual.SetIsVisible(false)?;
            self.waiting.get_or_insert(now);
            self.dest = destination(self.rect, size)?;
            self.pool.Recreate(&self.device, FORMAT, 1, size)?;
            self.size = size;
            return Ok(false);
        }
        if self.waiting.take().is_some() {
            self.visual.SetIsVisible(true)?;
        }
        Ok(true)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.visual.SetIsVisible(false);
        let _ = self.parent.Children().and_then(|c| c.Remove(&self.visual));
        if let Some(token) = self.arrived {
            let _ = self.pool.RemoveFrameArrived(token);
        }
        if let Some(token) = self.closed {
            let _ = self.item.RemoveClosed(token);
        }
        let _ = self.session.Close().inspect_err(failed);
        let _ = self.pool.Close().inspect_err(failed);
        let _ = self.device.Close().inspect_err(failed);
        let _ = self.surface.Close();
        if self.started {
            record("rotation.stop", 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::{Effect, Preview, View};

    #[test]
    fn only_a_matching_dragged_preview_with_motion_is_eligible() {
        let card = Rect::new(10., 20., 264., 190.);
        let mut view = View::new(800., 600., (90., 120.), true);
        assert!(!view.rotate_live_preview);
        view.rotate_live_preview = true;
        view.layer("tip:8", card);
        view.effect(Effect::Popup {
            quick: false,
            pivot: 0.5,
        });
        view.previews.push(Preview {
            window: 8,
            owner: 13,
            bounds: card,
            clip: card,
        });
        assert_eq!(Flow::from_view(&view).and_then(source), None);
        view.layer("drag:tip:9", card);
        view.effect(Effect::Ghost { tilt: 3. });
        assert_eq!(Flow::from_view(&view).and_then(source), None);
        view.previews[0].window = 9;
        assert_eq!(Flow::from_view(&view).and_then(source), Some(9));
        view.motion = false;
        assert_eq!(Flow::from_view(&view).and_then(source), None);
        view.reset(800., 600., (90., 120.), true);
        assert!(!view.rotate_live_preview);
        assert!(Flow::from_view(&view).is_none());
    }

    #[test]
    fn dragging_across_a_screen_edge_keeps_local_dpi_scaled_geometry() {
        let screen = Rect::new(0., 0., 800., 600.);
        let target = |x| {
            let card = Rect::new(x, 40., 264., 190.);
            inset(card, card.at(10., 41., 244., 136.), screen, 1.5)
        };
        let local = RECT {
            left: 15,
            top: 62,
            right: 381,
            bottom: 266,
        };
        assert_eq!(target(30.), Some(local));
        assert_eq!(target(-100.), Some(local));
        assert_eq!(target(795.), None);
        assert_eq!(target(f32::NAN), None);
    }

    #[test]
    fn resize_keeps_aspect_and_rejects_empty_or_oversized_sources() {
        let rect = RECT {
            left: 10,
            top: 41,
            right: 210,
            bottom: 141,
        };
        let fit = |width, height| {
            destination(
                rect,
                SizeInt32 {
                    Width: width,
                    Height: height,
                },
            )
        };
        let portrait = fit(1080, 2160).unwrap();
        assert_eq!((portrait.left, portrait.right), (75, 125));
        let wide = fit(4096, 2160).unwrap();
        assert_eq!((wide.left, wide.right), (5, 195));
        assert!(fit(4096, 2161).is_err());
        assert!(fit(0, 1080).is_err());
        assert!(fit(i32::MAX, i32::MAX).is_err());
    }

    #[test]
    fn first_frame_timeout_and_signals_are_bounded_without_a_callback_queue() {
        let signals = Signals::default();
        let at = Instant::now();
        assert!(!signals.frame_ready(Some(at), at).unwrap());
        signals.frame.store(true, Relaxed);
        signals.frame.store(true, Relaxed);
        assert!(signals.frame_ready(Some(at), at).unwrap());
        assert!(!signals.frame_ready(None, at + FIRST_FRAME).unwrap());
        assert!(signals.frame_ready(Some(at), at + FIRST_FRAME).is_err());
    }
}
