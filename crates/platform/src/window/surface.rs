use super::{
    overlay::{Region, Screen},
    *,
};
use crate::{
    accessibility::Bridge,
    thumbnails::{Flow, Thumbnails},
};
use glass_ui::view::{LauncherLens, RevealEdges};

// Last field of Surface. Destroy only after composition, UIA and DWM release
// their references, including on a failed initialisation or display removal.
struct NativeWindow(HWND);

impl Drop for NativeWindow {
    fn drop(&mut self) {
        // SAFETY: Only the creating STA ever owns or closes this HWND.
        unsafe {
            if IsWindow(Some(self.0)).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Plane {
    Interface,
    Widgets,
}

impl Plane {
    fn style(self) -> WINDOW_EX_STYLE {
        WS_EX_TOOLWINDOW
            | match self {
                Self::Interface => WS_EX_TOPMOST,
                Self::Widgets => WS_EX_NOACTIVATE,
            }
    }
}

fn create(screen: Option<Screen>, plane: Plane) -> Result<NativeWindow> {
    let mut ex = WS_EX_NOREDIRECTIONBITMAP;
    // SAFETY: All arguments are values or static strings. Neither kind of window
    // is visible until the host is ready. A popup never reserves a work area.
    unsafe {
        let (style, x, y, width, height) = if let Some(screen) = screen {
            ex |= plane.style();
            let r = screen.work;
            (WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top)
        } else {
            let dpi = GetDpiForSystem();
            let mut r = RECT {
                right: ((1280 * dpi / 96) as i32).min(GetSystemMetrics(SM_CXSCREEN) * 9 / 10),
                bottom: ((800 * dpi / 96) as i32).min(GetSystemMetrics(SM_CYSCREEN) * 8 / 10),
                ..Default::default()
            };
            AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false, ex, dpi)?;
            (
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                r.right - r.left,
                r.bottom - r.top,
            )
        };
        CreateWindowExW(
            ex,
            CLASS,
            w!("Glass"),
            style,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )
        .map(NativeWindow)
    }
}

pub(super) struct Surface {
    pub screen: Option<Screen>,
    pub backdrop: bool,
    pub dimensions: (f32, f32, f32),
    pub view: View,
    pub bridge: Bridge,
    pub thumbnails: Thumbnails,
    scene: Option<Scene>,
    region: Region,
    retirement: Option<Instant>,
    visible: bool,
    plane: Plane,
    widgets: Option<Box<Surface>>,
    published: Option<(glass_ui::view::WorkArea, f32)>,
    window: NativeWindow,
}

impl Drop for Surface {
    fn drop(&mut self) {
        if let Some(screen) = self.screen
            && self.plane == Plane::Interface
            && crate::guardian::supervised_desktop()
        {
            crate::guardian::work_area::detach(self.hwnd(), screen.display.id);
        }
    }
}

impl Surface {
    pub(super) fn resize(&mut self) -> Result<()> {
        self.dimensions = geometry(self.hwnd())?;
        if let Some(widgets) = &mut self.widgets {
            widgets.dimensions = geometry(widgets.hwnd())?;
        }
        Ok(())
    }

    /// Preserve the interface and desktop planes when Windows moves or scales a
    /// monitor. The widget window must never inherit the interface's topmost flag.
    pub(super) fn reposition(&mut self, screen: Screen) -> Result<()> {
        let hwnd = self.hwnd();
        let mut actual = RECT::default();
        let expected = screen.work;
        // SAFETY: Only this STA moves these owned popup windows. Keep both
        // z-order and focus unchanged, including on negative desktop origins.
        unsafe {
            GetWindowRect(hwnd, &mut actual)?;
            if actual != expected {
                SetWindowPos(
                    hwnd,
                    None,
                    expected.left,
                    expected.top,
                    expected.right - expected.left,
                    expected.bottom - expected.top,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )?;
            }
        }
        self.screen = Some(screen);
        self.dimensions = geometry(hwnd)?;
        if let Some(widgets) = &mut self.widgets {
            widgets.reposition(screen)?;
        }
        Ok(())
    }

    pub fn new(screen: Option<Screen>, renderer: &std::rc::Rc<Renderer>) -> Result<Self> {
        Self::build(screen, Plane::Interface, renderer)
    }

    fn build(
        screen: Option<Screen>,
        plane: Plane,
        renderer: &std::rc::Rc<Renderer>,
    ) -> Result<Self> {
        let window = create(screen, plane)?;
        let hwnd = window.0;
        let backdrop = if screen.is_none() {
            backdrop(hwnd);
            true
        } else {
            let enabled = 1_i32;
            // SAFETY: DWM copies the BOOL during this call on our own popup.
            unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_HOSTBACKDROPBRUSH,
                    (&raw const enabled).cast(),
                    size_of_val(&enabled) as u32,
                )
                .is_ok()
            }
        };
        let dimensions = geometry(hwnd)?;
        Ok(Self {
            screen,
            backdrop,
            dimensions,
            view: View::new(dimensions.0, dimensions.1, (-1., -1.), false),
            scene: Some(Scene::new(hwnd, screen.is_some(), renderer)?),
            bridge: Bridge::new(hwnd),
            thumbnails: Thumbnails::default(),
            region: Region::default(),
            retirement: None,
            visible: screen.is_none(),
            published: None,
            plane,
            widgets: None,
            window,
        })
    }

    pub fn hwnd(&self) -> HWND {
        self.window.0
    }

    pub fn owns(&self, hwnd: HWND) -> bool {
        self.hwnd() == hwnd || self.widgets.as_ref().is_some_and(|w| w.hwnd() == hwnd)
    }

    pub(super) fn hardware(&self) -> bool {
        self.scene.as_ref().is_some_and(Scene::hardware)
    }

    // Crossing a strip changes its entry animation and region. Motion within
    // it updates a single compositor value, including on the desktop plane.
    pub(super) fn launcher_pointer(&mut self, (x, y): (f32, f32)) -> bool {
        if let Some(scene) = &mut self.scene {
            scene.point_selection((x, y));
        }
        for (strip, input) in self.view.launcher_lenses.iter_mut().enumerate() {
            let Some(lens) = input else { continue };
            if lens.stays_inside(x, y) {
                if let Some(scene) = &mut self.scene {
                    let position = lens.layout.axis(x, y);
                    scene.launcher_pointer(strip, position);
                    lens.pointer = Some(position);
                }
            } else if lens.pointer.is_some() != lens.bounds.contains(x, y) {
                return true;
            }
        }
        self.widgets
            .as_mut()
            .is_some_and(|w| w.launcher_pointer((x, y)))
    }

    pub fn display(&self) -> Option<Display> {
        self.screen.map(|s| s.display)
    }

    pub(super) fn selection_moving(&self) -> bool {
        self.scene.as_ref().is_some_and(Scene::selection_moving)
    }

    pub(super) fn tick_selection(&mut self) -> Result<()> {
        if let Some(scene) = &mut self.scene {
            scene.tick_selection()?;
        }
        Ok(())
    }

    pub fn update_glow(&self, levels: crate::sources::GlowLevels) -> Result<()> {
        if (levels.media.is_some() && self.view.media_glow.is_some()
            || levels.discord.is_some() && self.view.discord_glow.is_some())
            && let Some(scene) = &self.scene
        {
            scene.update_glow(levels)?;
        }
        Ok(())
    }
    pub fn text_position(&self, x: f32, y: f32) -> Option<u32> {
        self.scene.as_ref()?.text_position(x, y)
    }

    pub fn layout(
        &mut self,
        app: &mut impl Host,
        cursor: (f32, f32),
        motion: bool,
        light: bool,
        active: bool,
    ) {
        let (width, height, scale) = self.dimensions;
        self.view.reset(width, height, cursor, motion);
        if let Some(widgets) = &mut self.widgets {
            self.view.buffers.prepend_widgets(&mut widgets.view.buffers);
        }
        if let Some(screen) = self.screen {
            let (top, bottom) = screen.reserved;
            self.view.reserved = (top as f32 / scale, bottom as f32 / scale);
        }
        self.view.system_light = light;
        self.view.collect_access = self.bridge.active() && (active || app.can_follow_pointer());
        if !self.view.collect_access {
            self.bridge.hide();
        }
        if !active && let Some(screen) = self.display() {
            app.draw_companion(&mut self.view, screen);
        } else {
            app.draw(&mut self.view);
        }
        if self.screen.is_some() {
            let hits = if active { app.hits() } else { &self.view.hits };
            playback::publish(self.hwnd(), scale, hits);
        }
    }

    pub(super) fn publish_work_area(&mut self) -> bool {
        let scale = self.dimensions.2;
        let next = self.view.work_area.map(|a| (a, scale));
        if self.screen.is_none()
            || next == self.published
            || self.view.fullscreen_client
            || !crate::guardian::work_area::publish(self.hwnd(), self.view.work_area, scale)
        {
            return false;
        }
        self.published = next;
        true
    }

    pub(super) fn sync_titles(&self, peers: &[Self]) -> Result<()> {
        let scene = self.scene.as_ref().ok_or(E_FAIL)?;
        let longest = peers
            .iter()
            .filter_map(|p| p.scene.as_ref())
            .fold(scene.longest_title, |max, p| max.max(p.longest_title));
        scene.sync_titles(longest)
    }

    pub fn render(&mut self, edge: Option<RevealEdges>) -> Result<bool> {
        let mut unavailable = false;
        if self.screen.is_some() && self.view.desktop_layers > 0 {
            if self.widgets.is_none() {
                let scene = self.scene.as_ref().ok_or(E_FAIL)?;
                let widgets = Self::build(self.screen, Plane::Widgets, &scene.renderer)?;
                // Signal a missing backdrop once. Repeating it on every paint
                // would keep requesting an immediate redraw on unsupported GPUs.
                unavailable = !widgets.backdrop;
                diagnostics::record("desktop.widgets", 1);
                self.widgets = Some(Box::new(widgets));
            }
            if let Some(widgets) = &mut self.widgets
                && widgets.stage_widgets(&mut self.view)
            {
                unavailable |= widgets.paint(None)?;
            }
        } else {
            self.widgets = None;
        }
        Ok(self.paint(edge)? || unavailable)
    }

    fn stage_widgets(&mut self, main: &mut View) -> bool {
        let same = same_widget_inputs(main, &self.view);
        split_widgets(main, &mut self.view);
        if same
            && self.retirement.is_none()
            && self
                .scene
                .as_ref()
                .is_some_and(|s| s.widgets_unchanged(&self.view, self.dimensions.2))
        {
            self.view.buffers.begin_paint();
            for model in self.view.layers.drain(..) {
                self.view.buffers.recycle(model.items);
            }
            return false;
        }
        true
    }

    fn paint(&mut self, edge: Option<RevealEdges>) -> Result<bool> {
        let hwnd = self.hwnd();
        let scale = self.dimensions.2;
        let flow = Flow::from_view(&self.view);
        let scene = self.scene.as_mut().ok_or(E_FAIL)?;
        let failed = scene.backdrop_failed;
        scene.render(&mut self.view, scale)?;
        if self.screen.is_some() {
            self.region.sync(hwnd, &self.view, scene, scale, edge)?;
            let deadline = scene
                .next_retirement()
                .into_iter()
                .chain(self.region.motion_deadline())
                .min();
            if self.retirement != deadline {
                self.retirement = deadline;
                // SAFETY: The timer belongs to this HWND and runs on our STA.
                unsafe {
                    if let Some(at) = deadline {
                        let wait =
                            at.saturating_duration_since(Instant::now()).as_millis() as u32 + 1;
                        if SetTimer(Some(hwnd), RETIRE, wait, None) == 0 {
                            return Err(Error::from_thread());
                        }
                    } else {
                        let _ = KillTimer(Some(hwnd), RETIRE);
                    }
                }
            }
        }
        if !self.visible {
            // SAFETY: Both windows belong to this STA. Keep the widget host
            // behind normal apps without changing any Explorer window.
            unsafe {
                if self.plane == Plane::Widgets {
                    SetWindowPos(
                        hwnd,
                        Some(HWND_BOTTOM),
                        0,
                        0,
                        0,
                        0,
                        SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    )?;
                } else {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
            }
            self.visible = true;
        }
        self.thumbnails.update_in_scene(
            hwnd,
            scale,
            &self.view.previews,
            flow,
            self.view.rotate_live_preview.then_some(&*scene),
        );
        if flow.is_some_and(|f| crate::thumbnails::hover::enabled(hwnd, f)) {
            scene.place_selection(hwnd);
        }
        self.bridge.publish(&self.view, scale);
        Ok(!failed && scene.backdrop_failed)
    }

    pub fn reset_device(&mut self, renderer: &std::rc::Rc<Renderer>) -> Result<()> {
        self.widgets = None;
        let hwnd = self.hwnd();
        self.thumbnails.update(hwnd, self.dimensions.2, &[], None);
        self.scene = None;
        self.scene = Some(Scene::new(hwnd, self.screen.is_some(), renderer)?);
        Ok(())
    }
}

fn same_widget_inputs(main: &View, previous: &View) -> bool {
    main.width == previous.width
        && main.height == previous.height
        && main.launcher_lenses[LauncherLens::DOCK] == previous.launcher_lenses[LauncherLens::DOCK]
}

// Keep a single layout, hit list and animation clock for both native windows.
// Move the display lists, never copy image buffers or capture the screen.
fn split_widgets(main: &mut View, widgets: &mut View) {
    let count = std::mem::take(&mut main.desktop_layers);
    widgets.reset(main.width, main.height, main.cursor, main.motion);
    widgets.speed = main.speed;
    widgets.calm = main.calm;
    widgets.launcher_lenses[LauncherLens::DOCK] = main.launcher_lenses[LauncherLens::DOCK].take();
    widgets.layers.extend(main.layers.drain(..count));
    if let Some((index, wave)) = main.ripple.take() {
        if index < count {
            widgets.ripple = Some((index, wave));
        } else {
            main.ripple = Some((index - count, wave));
        }
    }
}

// Exercise the same renderer and layouts without showing any HWND, installing
// shortcuts, activating an application or changing Explorer's taskbars.
#[cfg(feature = "measure-offscreen")]
pub(super) fn measure(app: &mut impl Host) -> Result<()> {
    let renderer = Renderer::new()?;
    let (displays, monitors) = monitors::enumerate(true)?;
    app.set_monitors(monitors);
    let mut screens = displays
        .into_iter()
        .map(|screen| Surface::new(Some(screen), &renderer))
        .collect::<Result<Vec<_>>>()?;
    let first = screens.first().ok_or(E_FAIL)?;
    let (w, h, dpi) = first.dimensions;
    let context = (
        first.hardware(),
        (w * dpi) as u32,
        (h * dpi) as u32,
        (96. * dpi) as u32,
    );
    let period = first
        .screen
        .and_then(|s| s.period)
        .unwrap_or(refresh_period());
    app.bind_display(first.display());
    diagnostics::record("offscreen.displays", screens.len() as i64);
    if std::env::var_os("GLASS_PROFILE_NO_GPU_COUNTERS").is_some() {
        diagnostics::record("offscreen.no_gpu_counters", 1);
    }
    let mut reused = 0;
    let light = crate::light_theme();
    let frames = if std::env::var_os("GLASS_LONG_SAMPLE").is_some() {
        1550
    } else {
        200
    };
    for _ in 0..frames {
        let start = Instant::now();
        crate::catalog::discard_unused();
        app.event(Event::Tick);
        for (index, screen) in screens.iter_mut().enumerate() {
            screen.layout(app, (-1., -1.), true, light, index == 0);
            if index == 0 {
                diagnostics::layout(&screen.view);
            }
            if screen.view.desktop_layers > 0 {
                if screen.widgets.is_none() {
                    screen.widgets = Some(Box::new(Surface::build(
                        screen.screen,
                        Plane::Widgets,
                        &renderer,
                    )?));
                    diagnostics::record("offscreen.widgets", 1);
                }
                let widgets = screen.widgets.as_mut().ok_or(E_FAIL)?;
                if widgets.stage_widgets(&mut screen.view) {
                    widgets
                        .scene
                        .as_mut()
                        .ok_or(E_FAIL)?
                        .render(&mut widgets.view, widgets.dimensions.2)?;
                } else {
                    reused += 1;
                }
            }
            screen
                .scene
                .as_mut()
                .ok_or(E_FAIL)?
                .render(&mut screen.view, screen.dimensions.2)?;
        }
        if let Some((first, peers)) = screens.split_first() {
            first.sync_titles(peers)?;
        }
        diagnostics::frame(start, period, || context);
        // SAFETY: Dispatch this STA's queued messages and keep its windows hidden.
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return Err(E_FAIL.into());
                }
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    diagnostics::record("offscreen.widgets_reused", reused);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::view::Rect;

    #[test]
    fn dock_input_and_display_changes_invalidate_widget_reuse() {
        let mut main = View::new(800., 600., (22., 22.), true);
        let previous = View::new(800., 600., (0., 0.), true);
        assert!(same_widget_inputs(&main, &previous));
        main.launcher_lenses[LauncherLens::DOCK] =
            LauncherLens::new(&main, Rect::new(0., 0., 90., 40.), 1., 135);
        assert!(!same_widget_inputs(&main, &previous));
        main.launcher_lenses = [None; 2];
        main.height += 1.;
        assert!(!same_widget_inputs(&main, &previous));
    }

    #[test]
    fn only_the_interface_can_float_over_applications() {
        assert_eq!(Plane::Widgets.style() & WS_EX_TOPMOST, WINDOW_EX_STYLE(0));
        assert_ne!(
            Plane::Widgets.style() & WS_EX_NOACTIVATE,
            WINDOW_EX_STYLE(0)
        );
        assert_ne!(Plane::Interface.style() & WS_EX_TOPMOST, WINDOW_EX_STYLE(0));
    }

    #[test]
    fn separate_widget_sublayers_but_keep_dialogs_and_input_in_the_host() {
        let mut main = View::new(2560., 1440., (100., 110.), true);
        let mut desktop = View::new(1., 1., (-1., -1.), false);
        let area = Rect::new(60., 90., 130., 60.);
        for key in ["widget:clock", "widget:quick", "dock:app", "news:footer"] {
            main.layer(key, area);
        }
        main.hit(area, "wd:move:clock");
        main.desktop_layers = main.layers.len();
        main.layer("bar:apps", area);
        main.layer("panel:player", area);
        let bar = LauncherLens::new(&main, area, 1., 140);
        let dock = LauncherLens::new(&main, area, 1., 155);
        main.launcher_lenses = [bar, dock];
        split_widgets(&mut main, &mut desktop);
        assert_eq!(main.launcher_lenses, [bar, None]);
        assert_eq!(desktop.launcher_lenses, [None, dock]);
        assert_eq!(desktop.layers.len(), 4);
        assert_eq!(desktop.cursor, main.cursor);
        assert_eq!(main.hits.len(), 1);
        assert_eq!(main.layers.len(), 2);
        assert_eq!(main.layers[0].key, "bar:apps");
        assert_eq!(main.layers[1].key, "panel:player");
        main.reset(2560., 1440., (-1., -1.), true);
        assert_eq!(main.desktop_layers, 0);
    }
}
