//! Build semantics only on demand and only for the currently interactive layer.
use super::{Desktop, Hit, PAGES, mixer_id, range, text_target};
use glass_ui::view::{AccessAction, Accessible, Rect, Role, View};

fn surface(rect: Rect, name: String, role: Role) -> Accessible {
    Accessible {
        hit: Hit {
            rect,
            action: String::new(),
        },
        name,
        role,
        focused: false,
        disabled: false,
        checked: None,
        value: None,
        range: None,
    }
}

fn envelope(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect::new(
        x,
        y,
        (a.x + a.width).max(b.x + b.width) - x,
        (a.y + a.height).max(b.y + b.height) - y,
    )
}

fn hint(cmd: &str, fullscreen: bool) -> Option<&'static str> {
    Some(match cmd {
        "fullscreen" if fullscreen => "Exit full screen · F11",
        "fullscreen" => "Full screen · F11",
        "guide" => "Preview guide",
        "desktop" => "Toggle desktop mode",
        "start" => "Start",
        "settings:General" => "Settings",
        "toggle:showTools" => "Hide controls · F1 to restore",
        "settings:Bar" => "Bar settings",
        "settings:Pills" => "Pill settings",
        "settings:Accounts" => "Connected accounts",
        "settings:Weather" => "Weather settings",
        "switch" => "Switch windows",
        "wd:edit" => "Edit widgets",
        "home" | "clockHome" => "Open Home",
        "notificationCentre" => "Windows Notification Centre (Win+N)",
        "hiddenIcons" => "Show hidden icons",
        "windowsTray" => "Open Windows tray",
        "trayQuick" => "Tray icons",
        "quick" => "Quick settings",
        "player" => "Player and playlists",
        "prev" => "Previous track",
        "next" => "Next track",
        "play" => "Play or pause",
        "playerMute" => "Mute or unmute player",
        "speaker" => "Player volume",
        "editShot" => "Edit picture",
        "home:pause" => "Pause or resume timer",
        "hardware" => "Hardware monitor",
        "taskManager" => "Open Task Manager",
        "openChatGPT" => "ChatGPT and Codex activity",
        "openDiscord" => "Discord",
        _ => return None,
    })
}

impl Desktop {
    fn tray_name(&self, action: &str) -> Option<&str> {
        let (kind, index) = action.split_once(':')?;
        let i = index.parse::<usize>().ok()?;
        match kind {
            "notifyIcon" => self.tray_buttons.items().get(i)?.name.lines().next(),
            "demoTray" => self.devices.tray_entry(i).map(|(name, _)| name),
            "trayApp" if !self.devices.preview => self.apps.get(i).map(String::as_str),
            _ => None,
        }
    }

    pub(crate) fn control_cursor(&self, action: &str) -> glass_ui::view::Cursor {
        use glass_ui::view::Cursor;
        let action = self
            .pressed
            .as_ref()
            .map_or(action, |p| p.hit.action.as_str());
        if text_target(action) {
            Cursor::Text
        } else if action.starts_with("wd:resize:") {
            Cursor::Resize
        } else if action.starts_with("sample:drag:")
            || action.starts_with("startPin:") && self.pressed.as_ref().is_some_and(|p| p.dragged)
            || self.widgets.editing() && action.starts_with("wd:move:")
        {
            Cursor::Move
        } else if focusable(action) {
            Cursor::Hand
        } else {
            Cursor::Arrow
        }
    }

    pub(crate) fn draw_hint(&self, v: &mut View) {
        let delay = self.hover_at.elapsed().as_millis();
        let tray = self.panel == "overflow";
        let focus = self.focus.filter(|_| tray).and_then(|i| v.hits.get(i));
        if (delay < 550 && focus.is_none())
            || (!tray
                && self.hover == "hiddenIcons"
                && (self.tray_hint_dismissed || self.hidden_icons.pending()))
            || self.pressed.is_some()
            || self.tooltip.is_some()
            || self.menu.is_some()
            || (!self.panel.is_empty() && !tray)
            || self.volume
            || self.pin_volume
        {
            return;
        }
        let hovered = super::target(&v.hits, v.cursor.0, v.cursor.1)
            .filter(|h| h.action == self.hover && delay >= 550);
        let Some(hit) = focus.or(hovered) else {
            return;
        };
        if tray && hit.action != "windowsTray" && !hit.action.starts_with("notifyIcon:") {
            return;
        }
        let Some(text) = hint(&hit.action, self.fullscreen).or_else(|| self.tray_name(&hit.action))
        else {
            if !self
                .bar
                .iter()
                .any(|(_, r)| r.contains(v.cursor.0, v.cursor.1))
            {
                self.widgets.draw_tip(v, &self.hover, delay);
            }
            return;
        };
        let a = if tray {
            self.panel_bounds.unwrap_or(hit.rect)
        } else {
            hit.rect
        };
        let w = (text.chars().count() as f32 * 7. + 24.).min(v.width - 16.);
        let x = (a.x + (a.width - w) / 2.).clamp(8., (v.width - w - 8.).max(8.));
        let y = if a.y < 52. || (tray && self.top()) {
            a.y + a.height + 8.
        } else {
            a.y - 44.
        };
        let r = glass_ui::view::Rect::new(x, y, w, 36.);
        v.layer(format!("tip:hint:{}", hit.action), r);
        v.effect(glass_ui::view::Effect::Popup {
            quick: true,
            pivot: 0.5,
        });
        v.glass(r, 13., 0.94, 0.52);
        v.center(r, text, 12.5, v.ink, false);
    }
}

pub(super) fn focusable(cmd: &str) -> bool {
    !matches!(
        cmd,
        "" | "inside" | "volumeInside" | "inkSurface" | "wd:panel" | "wd:backdrop"
    ) && !["drag:", "wd:move:", "wd:resize:", "sample:drag:"]
        .iter()
        .any(|key| cmd.starts_with(key))
}

fn current(hits: &[Hit], base: usize, hit: &Hit) -> Option<usize> {
    focusable(&hit.action).then_some(())?;
    hits.get(base..)?
        .iter()
        .position(|h| h == hit)
        .map(|i| i + base)
}

fn fraction(min: f64, max: f64, value: f64) -> Option<f32> {
    (min < max && (min..=max).contains(&value)).then(|| ((value - min) / (max - min)) as f32)
}

impl Desktop {
    fn slider(&self, cmd: &str) -> Option<(f64, f64, f64, f64)> {
        if let Some(id) = cmd.strip_prefix("discord:volume:") {
            let m = self
                .discord
                .snapshot()
                .members
                .iter()
                .find(|m| m.id == id && !m.me)?;
            return Some((0., 200., 1., m.volume.into()));
        }
        if let Some((min, max, key)) = range(cmd) {
            let step = if key == "pillWidth" { 5. } else { 1. };
            return Some((min.into(), max.into(), step, self.cfg.number(key).into()));
        }
        if let Some(key) = cmd.strip_prefix("wd:range:") {
            let (min, max, current) = self.widgets.range_value(key)?;
            return Some((min.into(), max.into(), 1., current.into()));
        }
        let volume = match cmd {
            "brightness" => return Some((10., 100., 1., self.brightness.into())),
            "seek" => {
                let t = self
                    .track
                    .as_ref()
                    .filter(|t| t.can_seek && t.duration > 0)?;
                return Some((0., t.duration.into(), 1., t.position.min(t.duration).into()));
            }
            "master" => self.media.system_volume()?,
            "exampleLevel" => self.devices.volume()?,
            "appLevel" | "playerVolume" => self.player_volume()?,
            _ => self.mixer_volume(mixer_id(cmd)?)?,
        };
        Some((0., 100., 1., volume.percent.into()))
    }

    pub(crate) fn describe_controls(&self, v: &mut View) {
        if self.menu.is_none()
            && self.panel.is_empty()
            && let Some(bounds) = v
                .layers
                .iter()
                .filter(|l| l.key.starts_with("bar:"))
                .map(|l| l.bounds)
                .reduce(envelope)
        {
            v.accessible
                .push(surface(bounds, "Taskbar".into(), Role::Toolbar));
        }
        for layer in &v.layers {
            let (role, name) = match layer.key.as_str() {
                "bar:pill" if self.toast.is_some() => {
                    let Some((source, text, _)) = &self.toast else {
                        continue;
                    };
                    (Role::Status, format!("{source} · {text}"))
                }
                "menu" => (Role::Menu, "Context menu".into()),
                "tools" if self.menu.is_none() => (Role::Toolbar, "Preview controls".into()),
                "widget:tools" if self.menu.is_none() => (Role::Toolbar, "Edit widgets".into()),
                "notice" => (
                    Role::Status,
                    self.notice
                        .as_ref()
                        .map_or_else(String::new, |(text, _)| text.clone()),
                ),
                id if self.menu.is_none() && id.starts_with("panel:") => {
                    (Role::Dialog, id[6..].replace(':', " "))
                }
                _ => continue,
            };
            v.accessible.push(surface(layer.bounds, name, role));
        }
        let label = |key: &str| {
            v.labels
                .get(key)
                .cloned()
                .unwrap_or_else(|| key.replace(':', " "))
        };
        for (i, hit) in v
            .hits
            .iter()
            .enumerate()
            .skip(self.focus_base)
            .filter(|(_, h)| focusable(&h.action))
            .enumerate()
            .filter_map(|(visible, (i, hit))| {
                (visible < 512 || self.focus == Some(i)).then_some((i, hit))
            })
        {
            let cmd = hit.action.as_str();
            let (key, arg) = cmd.split_once(':').unwrap_or((cmd, ""));
            let mut checked = v.checked.get(cmd).copied();
            let mut role = if checked.is_some() {
                Role::Toggle
            } else {
                Role::Button
            };
            let range_info = self.slider(cmd);
            let name = match key {
                "notificationCentre" => match self.badges.notifications {
                    Some(1) => "Windows Notification Centre, 1 new notification".into(),
                    Some(n) => format!("Windows Notification Centre, {n} new notifications"),
                    None => "Windows Notification Centre".into(),
                },
                "clockHome" => format!("Open {}", self.cfg.text("clockClick")),
                "query" => match self.panel.as_str() {
                    "start" => self.start_page.hint().unwrap_or("Search apps and actions"),
                    "switch" => "Filter windows",
                    "settings" => "Search settings",
                    _ => "Player input",
                }
                .into(),
                "home" if text_target(cmd) => match arg {
                    "task" => "New task",
                    "find" => "Search Stash",
                    "newClip" => "New text in Stash",
                    _ if arg.starts_with("event:") => "New calendar event",
                    _ => "Timer minutes",
                }
                .into(),
                "home" if matches!(arg, "tasks" | "notifications" | "stash") => {
                    role = Role::Tab;
                    v.labels.get(cmd).cloned().unwrap_or_else(|| label(arg))
                }
                "wd" if arg.starts_with("catalog:") => {
                    role = Role::Tab;
                    v.labels.get(cmd).cloned().unwrap_or_else(|| label(arg))
                }
                "history" if matches!(arg, "windows" | "sharex") => {
                    role = Role::Tab;
                    v.labels.get(cmd).cloned().unwrap_or_else(|| label(arg))
                }
                "fullscreen" | "next" | "speaker" | "guide" | "switch" | "playerMute" => {
                    hint(cmd, self.fullscreen).unwrap_or(cmd).into()
                }
                "page" => {
                    role = Role::Tab;
                    let page = arg.parse::<usize>().ok();
                    checked = Some(self.query.trim().is_empty() && page == Some(self.page));
                    page.and_then(|i| PAGES.get(i))
                        .unwrap_or(&"Settings")
                        .to_string()
                }
                "openGmail" => "Gmail inbox count".into(),
                "customPill" => self.cfg.pill_name(arg).unwrap_or("Custom pill").to_string(),
                "toggle" => {
                    role = Role::Toggle;
                    checked = Some(self.cfg.enabled(arg));
                    label(arg)
                }
                "set" if let Some((field, choice)) = arg.split_once(':') => {
                    role = Role::ListItem;
                    checked = Some(self.cfg.choice_selected(field, choice));
                    let choice = crate::panels::preferences::choice_label(&self.cfg, field, choice);
                    format!("{} · {choice}", label(field))
                }
                "edit" => {
                    role = Role::Edit;
                    if arg == "accent" {
                        "Custom colour".into()
                    } else {
                        label(arg)
                    }
                }
                "range" => {
                    let name = range(cmd).map_or(arg, |(_, _, field)| field);
                    if name.starts_with("opacity:") {
                        format!("{} opacity", label(name))
                    } else {
                        label(name)
                    }
                }
                "activate" | "preview" | "closeApp" => {
                    let window = arg
                        .parse()
                        .ok()
                        .and_then(|id: isize| self.windows.iter().find(|w| w.id == id));
                    let title = window.map_or("window", |w| w.title.as_str());
                    let mut label = format!(
                        "{} {title}",
                        if key != "closeApp" {
                            "Switch to"
                        } else {
                            "Close"
                        }
                    );
                    if key == "activate"
                        && let Some(status) = window.and_then(|w| self.badges.get(w))
                    {
                        if let Some(n) = status.badge {
                            label.push_str(&format!(", badge {n}"));
                        }
                        if let Some(p) = status.progress {
                            label.push_str(&format!(", {p}% complete"));
                        }
                    }
                    label
                }
                "launch" => arg
                    .parse()
                    .ok()
                    .and_then(|i: usize| self.apps.get(i))
                    .map_or_else(|| "Launch".into(), |app| format!("Launch {app}")),
                "notifyIcon" => arg
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.tray_buttons.items().get(i))
                    .map_or_else(|| "Notification icon".into(), |item| item.name.clone()),
                "windowsTray" => "Open Windows tray".into(),
                "demoTray" | "trayApp" if let Some(name) = self.tray_name(cmd) => {
                    if self.devices.preview {
                        format!("{name} preview menu")
                    } else {
                        format!("{name} menu")
                    }
                }
                "exampleMixLevel" | "exampleMixMute" => {
                    let name = arg
                        .parse()
                        .ok()
                        .and_then(|id| self.example_mix.row(id))
                        .map_or("app", |r| r.name.as_str());
                    let label = if key == "exampleMixMute" {
                        "Mute"
                    } else {
                        "Volume"
                    };
                    format!("{label} · {name} example")
                }
                "mixLevel" | "mixMute" | "mixClose" | "mixForce" => {
                    let app = arg
                        .parse::<u64>()
                        .ok()
                        .and_then(|id| {
                            self.media
                                .mixer_rows()?
                                .iter()
                                .find(|row| row.id == id)
                                .map(|row| row.name.clone())
                        })
                        .unwrap_or_default();
                    match key {
                        "mixClose" => format!("Show force close confirmation for {app}"),
                        "mixForce" => {
                            format!("Click to force close {app}. Unsaved work may be lost.")
                        }
                        "mixMute" => format!("Toggle mute {app}"),
                        _ => format!("Volume {app}"),
                    }
                }
                "prev" => "Previous track".into(),
                "play" => "Play or pause".into(),
                "appLevel" | "playerVolume" => "Player volume".into(),
                "master" => "System volume".into(),
                "exampleLevel" => "Example volume".into(),
                "stopGame" => "End game preview".into(),
                "quick" if arg.is_empty() => "Quick settings".into(),
                "quick" if arg == "Tray" => "Pin icons".into(),
                "quick" => format!("Open {arg}"),
                "wd" if matches!(arg, "input" | "news:address" | "news:label") => {
                    role = Role::Edit;
                    v.labels
                        .get(cmd)
                        .cloned()
                        .unwrap_or_else(|| "Text input".into())
                }
                _ => v
                    .labels
                    .get(cmd)
                    .cloned()
                    .or_else(|| hint(cmd, self.fullscreen).map(str::to_owned))
                    .unwrap_or_else(|| label(cmd)),
            };
            if self.menu.is_some() {
                role = Role::MenuItem;
            } else if text_target(cmd) {
                role = Role::Edit;
            } else if range_info.is_some() {
                role = Role::Slider;
            }
            let name = if self.menu.is_some() {
                v.labels.get(cmd).cloned().unwrap_or(name)
            } else {
                name
            };
            v.accessible.push(Accessible {
                hit: hit.clone(),
                name,
                role,
                focused: self.focus == Some(i),
                disabled: false,
                checked,
                value: if key == "edit" {
                    Some(if self.edit == arg {
                        self.draft.value.clone()
                    } else {
                        self.cfg.text(arg).into()
                    })
                } else if role == Role::Edit {
                    self.field_value(cmd).map(str::to_owned)
                } else {
                    range_info.map(|(_, _, _, level)| level.to_string())
                },
                range: range_info,
            });
        }
    }

    pub(super) fn access(&mut self, hit: &Hit, action: AccessAction) -> bool {
        let Some(i) = current(&self.actions, self.focus_base, hit) else {
            return false;
        };
        if self.pressed.is_some() {
            return false;
        }
        let cmd = hit.action.as_str();
        if cmd.starts_with("mixForce:") && matches!(action, AccessAction::Invoke) {
            return false;
        }
        if !matches!(action, AccessAction::SetText(_))
            && self.menu.is_none()
            && !self.edit.is_empty()
            && cmd.strip_prefix("edit:") != Some(self.edit.as_str())
            && !self.save_field()
        {
            return false;
        }
        match action {
            AccessAction::Focus => {
                self.focus = Some(i);
                self.focus_field(cmd);
            }
            AccessAction::Invoke if self.slider(cmd).is_none() => {
                self.focus = Some(i);
                let panel = self.panel.clone();
                self.command(cmd);
                if self.pending_focus.is_none()
                    && !panel.is_empty()
                    && panel == self.panel
                    && self.menu.is_none()
                {
                    self.pending_focus = Some(cmd.to_owned());
                }
            }
            AccessAction::Invoke => return false,
            AccessAction::SetText(text) => {
                // Reuse typing's selection and validation. Never focus another
                // control or submit a draft as a side effect of replacing text.
                if !text_target(cmd)
                    || self.menu.is_some()
                    || self.focus != Some(i)
                    || self.field != cmd
                    || text.len() > 4096
                    || text.chars().any(char::is_control)
                {
                    return false;
                }
                let previous = self.draft.clone();
                self.text_command("all");
                self.change_text(&text);
                if self.draft.value != text {
                    self.draft = previous;
                }
            }
            AccessAction::SetValue(value) => {
                let Some((min, max, _, _)) = self.slider(cmd) else {
                    return false;
                };
                let Some(t) = fraction(min, max, value) else {
                    return false;
                };
                if cmd == "seek" {
                    self.seek(value.round() as u32);
                } else {
                    let r = hit.rect;
                    self.adjust(hit, r.x + t * r.width, r.y + (1. - t) * r.height);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_envelope_includes_offset_groups_without_expanding_to_the_desktop() {
        let bounds = envelope(
            Rect::new(230., 10., 90., 45.),
            Rect::new(80., 7., 125., 44.),
        );
        assert_eq!(bounds, Rect::new(80., 7., 240., 48.));
        let node = surface(bounds, "Taskbar".into(), Role::Toolbar);
        assert_eq!(node.name, "Taskbar");
        assert!(!focusable(&node.hit.action));
    }

    #[test]
    fn stale_modal_hidden_and_decorative_items_reject_automation() {
        let mut hit = Hit {
            rect: Rect::new(0., 0., 42., 32.),
            action: "quick".into(),
        };
        let visible = [hit.clone()];
        assert_eq!(current(&visible, 0, &hit), Some(0));
        assert_eq!(current(&visible, 1, &hit), None);
        hit.rect.x += 10.;
        assert_eq!(current(&visible, 0, &hit), None);
        hit.action = "inside".into();
        assert_eq!(current(std::slice::from_ref(&hit), 0, &hit), None);
    }

    #[test]
    fn invalid_automation_values_do_not_become_volume_commands() {
        assert_eq!(fraction(10., 100., 55.), Some(0.5));
        for v in [9., 101., f64::NAN, f64::INFINITY] {
            assert_eq!(fraction(10., 100., v), None);
        }
        assert_eq!(fraction(0., 0., 0.), None);
    }
}
