use super::*;
use serde_json::json;

#[test]
fn start_icons_round_trip_and_reject_unknown_names() {
    for &name in crate::bar::start_icon::NAMES {
        let mut settings = Settings::default();
        settings.set_text("startIcon", name);
        settings.set_text("startIcon", "invalid");
        let restored: Settings =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        assert_eq!(restored.text("startIcon"), name);
    }
}

#[test]
fn no_display_survives_unplugging_and_is_reversible() {
    let mut cfg = Settings::default();
    let order = cfg.order().to_vec();
    cfg.set_text("display.discord", "None");
    cfg.toggle("both");
    assert!(
        cfg.pill_rows("discord")
            .iter()
            .any(|row| row.key == "display.discord")
    );
    let mut cfg: Settings = serde_json::from_value(serde_json::to_value(cfg).unwrap()).unwrap();
    for monitor in [Some(true), Some(false), None] {
        assert!(!cfg.shows_pill("discord", monitor));
    }
    assert!(!cfg.pill_active("discord"));
    cfg.set_text("display.discord", "All");
    assert!(cfg.pill_active("discord"));
    assert!(cfg.shows_pill("discord", None));
    assert_eq!(cfg.order(), order);
}

#[test]
fn monitor_choices_follow_role_and_never_hide_pills_on_a_single_display() {
    let mut cfg = Settings::default();
    assert!(
        cfg.pill_rows("pill")
            .iter()
            .any(|r| r.key == "display.pill")
    );
    cfg.set_text("display.pill", "Primary");
    cfg.set_text("display.apps", "Secondary");
    cfg.set_text("display.unknown", "Secondary");
    cfg.set_text("display.apps", "Wrong");
    let mut cfg: Settings = serde_json::from_value(serde_json::to_value(cfg).unwrap()).unwrap();
    assert_eq!(cfg.text("display.unknown"), "");
    for primary in [true, false] {
        assert_eq!(cfg.shows_pill("pill", Some(primary)), primary);
        assert_eq!(cfg.shows_pill("apps", Some(primary)), !primary);
        assert!(cfg.shows_pill("status", Some(primary)));
    }
    assert!(cfg.shows_pill("apps", None));
    cfg.toggle("both");
    assert!(cfg.shows_pill("apps", Some(true)));
    let rows: Vec<_> = cfg
        .order()
        .iter()
        .flat_map(|id| cfg.pill_rows(id))
        .collect();
    let display = rows.iter().filter(|r| r.key.starts_with("display."));
    assert!(display.clone().any(|r| r.key == "display.apps"));
    assert!(
        display
            .clone()
            .all(|r| r.kind == Kind::Choice(&["All", "None"]))
    );
    assert!(cfg.choice_selected("display.apps", "All"));
    assert!(!cfg.choice_selected("display.apps", "Secondary"));
    cfg.toggle("both");
    assert!(cfg.choice_selected("display.apps", "Secondary"));
    cfg.preset("reset");
    assert!(cfg.shows_pill("apps", Some(true)));
}

#[test]
fn video_rotation_is_separate_from_animation_and_requires_opt_in() {
    let mut settings = Settings::default();
    assert!(settings.enabled("animate"));
    assert!(!settings.enabled("rotateLive"));
    settings.toggle("rotateLive");
    assert!(settings.enabled("rotateLive"));
    settings.toggle("animate");
    assert!(settings.enabled("rotateLive"));
}

#[test]
fn alt_tab_is_enabled_by_default_and_can_return_to_windows() {
    let mut cfg = Settings::default();
    assert!(cfg.enabled("altKey"));
    cfg.toggle("altKey");
    assert!(!cfg.enabled("altKey"));
    cfg.toggle("altKey");
    assert!(cfg.enabled("altKey"));
}

#[test]
fn defaults_and_choices_match_every_visible_control() {
    let settings = Settings::default();
    for page in 0..PAGES.len() {
        let rows = settings.rows(page);
        assert!(!rows.is_empty());
        for row in rows {
            match row.kind {
                Kind::Range(min, max) => assert!((min..=max).contains(&settings.number(&row.key))),
                Kind::Choice(items) => assert!(items.contains(&settings.text(&row.key))),
                Kind::Action => assert!(!row.button().is_empty()),
                _ => {}
            }
        }
    }
    assert!(settings.rows(PAGES.len()).is_empty());
    assert_eq!(settings.text("startIcon"), "Windows");
    assert_eq!(settings.text("position"), "Bottom");
    assert_eq!(settings.text("align"), "Centre");
}

#[test]
fn title_scroll_speed_preserves_a_hidden_choice_until_full_reset() {
    let mut cfg = Settings::default();
    let rows = cfg.rows(1);
    let toggle = rows
        .iter()
        .position(|row| row.key == "scrollTitle")
        .unwrap();
    assert_eq!(rows[toggle + 1].key, "scrollSpeed");
    assert_eq!(rows[toggle + 1].kind, Kind::Range(10, 60));
    assert_eq!(cfg.number("scrollSpeed"), 24);
    cfg.set_number("scrollSpeed", 0);
    assert_eq!(cfg.number("scrollSpeed"), 10);
    cfg.set_number("scrollSpeed", 99);
    assert_eq!(cfg.number("scrollSpeed"), 60);
    cfg.set_number("scrollSpeed", 17);
    cfg.toggle("scrollTitle");
    assert!(!cfg.rows(1).iter().any(|r| r.key == "scrollSpeed"));
    cfg.preset("equal");
    assert_eq!(cfg.number("scrollSpeed"), 17);
    assert!(!cfg.enabled("scrollTitle"));
    cfg.preset("reset");
    assert!(cfg.enabled("scrollTitle"));
    assert_eq!(cfg.number("scrollSpeed"), 24);
}

#[test]
fn bar_limits_and_conditional_controls_follow_their_owners() {
    let mut s = Settings::default();
    let visible = |s: &Settings, key: &str| s.rows(3).iter().any(|row| row.key == key);
    assert!(!visible(&s, "pillHeight"));
    assert!(visible(&s, "reserve"));
    assert!(!visible(&s, "units"));
    s.toggle("uniform");
    s.toggle("equal");
    s.set_text("hide", "Always");
    assert!(visible(&s, "pillHeight"));
    assert!(!visible(&s, "reserve"));
    assert!(visible(&s, "units"));
    s.set_number("iconSize", 200);
    assert_eq!(s.number("size"), 48);
    s.set_number("size", -10);
    assert_eq!(s.number("iconSize"), 28);
    s.set_number("pillWidth", 103);
    assert_eq!(s.number("pillWidth"), 105);
    s.set_number("shadow", i32::MAX);
    assert_eq!(s.number("shadow"), 140);
}

#[test]
fn shared_opacity_preserves_widget_and_pill_preferences() {
    let mut s = Settings::default();
    s.set_extra(
        "desktops",
        json!({"clock":{"textOnly":true,"opacity":42,"shadow":105}}),
    );
    s.set_text("background", "Wallpaper");
    assert_eq!(s.opacity("apps"), 77);
    s.set_number("opacity:apps", 31);
    s.toggle("unifiedOpacity");
    s.set_number("sharedOpacity", 0);
    assert_eq!(s.opacity("apps"), 0);
    assert_eq!(s.number("opacity:apps"), 31);
    s.reset_opacity("apps");
    s.set_number("sharedOpacity", 85);
    assert_eq!(s.opacity("clock"), 85);
    s.toggle("unifiedOpacity");
    assert_eq!(s.opacity("apps"), 31);
    assert_eq!(s.opacity("clock"), 0);
    s.reset_opacity("clock");
    s.reset_opacity("apps");
    assert_eq!(s.opacity("apps"), 77);
    assert_eq!(s.opacity("clock"), 62);
    assert_eq!(s.extra("desktops").unwrap()["clock"]["shadow"], 105);
}

#[test]
fn background_rows_follow_effective_tray_and_keep_hidden_values() {
    let mut s = Settings::default();
    let row_count = |s: &Settings, has_tray| {
        s.rows_with_tray(2, has_tray)
            .iter()
            .filter(|row| row.key == "opacity:tray")
            .count()
    };
    assert_eq!(row_count(&s, false), 0);
    assert_eq!(row_count(&s, true), 1);
    assert!(!s.enabled("island:tray"));
    s.set_extra("tray", json!(["example"]));
    s.move_island("tray", 0);
    s.set_number("opacity:tray", 13);
    assert_eq!(s.visible_order(true).next(), Some("tray"));
    assert_eq!(row_count(&s, false), 0);
    assert_eq!(row_count(&s, true), 1);
    assert_eq!(s.opacity("tray"), 13);
    s.set_extra("tray", json!([]));
    assert!(!s.rows(2).iter().any(|row| row.key == "opacity:tray"));
    s.set_extra("tray", json!(["example"]));
    assert_eq!(s.visible_order(true).next(), Some("tray"));
    s.preset("reset");
    assert_eq!(s.extra("tray"), Some(&json!(["example"])));
    assert_eq!(s.visible_order(true).last(), Some("tray"));
    assert_eq!(s.opacity("tray"), 58);
    s.include_tray();
    s.include_tray();
    s.move_island("tray", 1);
    assert_eq!(s.visible_order(true).nth(1), Some("tray"));
    assert_eq!(row_count(&s, true), 1);
}

#[test]
fn every_island_and_widget_keeps_its_own_opacity_across_global_changes() {
    let mut cfg = Settings::default();
    for (id, _) in ISLANDS {
        cfg.set_number(&format!("opacity:{id}"), 27);
    }
    for (id, ..) in WIDGETS {
        cfg.set_number(&format!("opacity:{id}"), 39);
    }
    cfg.set_text("background", "Solid");
    cfg.toggle("unifiedOpacity");
    cfg.set_number("sharedOpacity", 0);
    for (id, _) in ISLANDS {
        assert_eq!(cfg.opacity(id), 0);
        cfg.reset_opacity(id);
    }
    for (id, ..) in WIDGETS {
        assert_eq!(cfg.opacity(id), 0);
        cfg.set_number(&format!("opacity:{id}"), 99);
    }
    cfg.toggle("unifiedOpacity");
    for (id, _) in ISLANDS {
        assert_eq!(cfg.opacity(id), 27);
        cfg.reset_opacity(id);
        assert_eq!(cfg.opacity(id), 100);
    }
    for (id, _, default) in WIDGETS {
        assert_eq!(cfg.opacity(id), 39);
        cfg.reset_opacity(id);
        assert_eq!(cfg.opacity(id), default);
    }
}

#[test]
fn presets_preserve_personal_data_and_only_reset_intended_preferences() {
    let mut s = Settings::default();
    s.set_extra("home", json!({"todo":[{"text":"example","done":false}]}));
    s.set_extra("tray", json!(["example"]));
    s.set_number("opacity:cpu", 15);
    s.set_number("opacity:quick", 39);
    s.toggle("island:weather");
    s.move_island("weather", 0);
    s.preset("original");
    assert_eq!(s.number("size"), 40);
    assert!(!s.enabled("equal"));
    assert_eq!(s.text("startIcon"), "Four dots");
    s.preset("equal");
    assert_eq!(s.order()[0], "weather");
    assert_eq!(s.opacity("cpu"), 15);
    assert!(s.rows(2).iter().any(|r| r.key == "opacity:tray"));
    s.preset("reset");
    assert_eq!(s.order(), Settings::default().order());
    assert_eq!(s.opacity("cpu"), 58);
    assert_eq!(s.opacity("quick"), 39);
    assert_eq!(s.extra("home").unwrap()["todo"][0]["text"], "example");
}

#[test]
fn reject_unknown_choices_invalid_colours_and_overlong_utf16() {
    let mut s = Settings::default();
    s.set_text("theme", "Unavailable");
    s.set_text("accent", "#12ff00");
    s.set_text("accent", "#zzzzzz");
    s.set_text("name", &"\u{1f980}".repeat(18));
    s.set_text("name", &"\u{1f980}".repeat(19));
    assert_eq!(s.text("theme"), "Dark");
    assert_eq!(s.text("accent"), "#12ff00");
    assert_eq!(s.text("name").chars().count(), 18);
}
