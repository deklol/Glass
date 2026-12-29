//! One-way Codex status hook. Never print hook output or retain prompt text.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), windows_subsystem = "windows")]

use glass_platform::codex::bridge::{Event, Kind, send};
use serde::Deserialize;
use std::io::{self, Read};

const MAX_INPUT: u64 = 1024 * 1024;

#[derive(Deserialize)]
enum HookName {
    UserPromptSubmit,
    Stop,
    Interrupt,
}

#[derive(Deserialize)]
struct Hook {
    session_id: String,
    turn_id: String,
    hook_event_name: HookName,
}

fn event(input: impl Read) -> Option<Event> {
    // Stream unknown fields past Serde. One extra byte distinguishes real EOF
    // from a longer document whose first MAX_INPUT bytes happen to be valid.
    let mut input = input.take(MAX_INPUT + 1);
    let hook: Hook = serde_json::from_reader(&mut input).ok()?;
    if input.limit() == 0 || hook.session_id.trim().is_empty() || hook.turn_id.trim().is_empty() {
        return None;
    }
    Some(Event {
        session_id: hook.session_id,
        turn_id: hook.turn_id,
        kind: match hook.hook_event_name {
            HookName::UserPromptSubmit => Kind::Start,
            HookName::Stop => Kind::Stop,
            HookName::Interrupt => Kind::Interrupt,
        },
    })
}

fn main() {
    if let Some(event) = event(io::stdin().lock()) {
        // The bridge validates both UUIDs. An absent Glass session is harmless.
        let _ = send(&event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa";
    const TURN: &str = "bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb";

    fn input(name: &str) -> String {
        serde_json::json!({
            "session_id": SESSION, "turn_id": TURN, "hook_event_name": name,
            "prompt": "synthetic", "last_assistant_message": "ignored",
            "extra": [{"session_id": "nested", "hook_event_name": "Stop"}]
        })
        .to_string()
    }

    #[test]
    #[ignore = "requires a scanned helper path and no running Glass hook receiver"]
    fn trial_hook_forwards_only_lifecycle_data_from_redirected_input() {
        use glass_platform::codex::bridge::Inbox;
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let program = std::env::var_os("GLASS_TEST_HOOK").expect("scanned helper");
        let mut inbox = Inbox::default();
        for (name, kind) in [
            ("UserPromptSubmit", Kind::Start),
            ("Stop", Kind::Stop),
            ("Interrupt", Kind::Interrupt),
        ] {
            let mut child = Command::new(&program)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input(name).as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success() && output.stdout.is_empty() && output.stderr.is_empty()
            );
            let event = inbox.poll().expect("delivered status");
            assert_eq!(event.kind, kind);
            assert_eq!(event.session_id, SESSION);
            assert_eq!(event.turn_id, TURN);
            assert!(inbox.poll().is_none());
        }
    }

    #[test]
    fn maps_only_turn_lifecycle_fields() {
        for (name, kind) in [
            ("UserPromptSubmit", Kind::Start),
            ("Stop", Kind::Stop),
            ("Interrupt", Kind::Interrupt),
        ] {
            let parsed = event(input(name).as_bytes()).unwrap();
            assert_eq!(parsed.kind, kind);
            assert_eq!(parsed.session_id, SESSION);
            assert_eq!(parsed.turn_id, TURN);
        }
    }

    #[test]
    fn ignores_unrelated_incomplete_or_ambiguous_input() {
        let stop = input("Stop");
        for invalid in [
            input("PostToolUse"),
            stop.replace(SESSION, ""),
            stop.replace(TURN, " "),
            stop.replace("turn_id", "missing"),
            stop.replace("turn_id", "session_id"),
            format!("{stop}{{}}"),
            "{".into(),
        ] {
            assert!(event(invalid.as_bytes()).is_none());
        }
    }

    #[test]
    fn rejects_truncation_even_after_a_valid_object() {
        let mut bytes = input("Stop").into_bytes();
        bytes.resize(MAX_INPUT as usize, b' ');
        assert!(event(bytes.as_slice()).is_some());
        bytes.push(b' ');
        assert!(event(bytes.as_slice()).is_none());
    }
}
