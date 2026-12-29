//! Track mailbox changes only while an approved, visible Gmail pill is active.
//! No cursor, page token or message ID is written to disk.
use super::{INTERVAL, INVALID, Outcome, account::unread};
use crate::service_web::{Endpoint, GMAIL_HISTORY_GAP};
use serde::Deserialize;
use std::{borrow::Cow, collections::HashSet, time::Instant};

#[derive(Clone, Copy)]
pub(super) struct Snapshot {
    cursor: u64,
    unread: u32,
    counted: Instant,
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Reading {
    pub count: u32,
    pub arrivals: u32,
    pub reset: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<'a> {
    #[serde(borrow)]
    history_id: Cow<'a, str>,
    next_page_token: Option<String>,
    #[serde(default, borrow)]
    history: Vec<Record<'a>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record<'a> {
    #[serde(borrow)]
    id: Cow<'a, str>,
    #[serde(default)]
    messages_added: Vec<Added>,
}

#[derive(Deserialize)]
struct Added {
    message: Message,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    id: Box<str>,
    label_ids: Option<Inbox>,
}

// Classify labels as they arrive. Even a large set of user labels costs one
// boolean per message; the actual names never need to be stored.
struct Inbox(bool);

impl<'de> Deserialize<'de> for Inbox {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "UPPERCASE")]
        enum Label {
            Inbox,
            Draft,
            Spam,
            Trash,
            #[serde(other)]
            Other,
        }

        struct Labels;
        impl<'de> serde::de::Visitor<'de> for Labels {
            type Value = Inbox;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an array of Gmail labels")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Inbox, A::Error> {
                let (mut inbox, mut excluded) = (false, false);
                while let Some(label) = seq.next_element()? {
                    match label {
                        Label::Inbox => inbox = true,
                        Label::Spam | Label::Trash | Label::Draft => excluded = true,
                        Label::Other => {}
                    }
                }
                Ok(Inbox(inbox && !excluded))
            }
        }
        decoder.deserialize_seq(Labels)
    }
}

fn history_id(id: &str) -> Outcome<u64> {
    id.parse()
        .ok()
        .filter(|n| *n > 0 && !id.starts_with('+'))
        .ok_or(INVALID)
}

fn additions(
    start: u64,
    mut request: impl FnMut(Option<&str>) -> Outcome<Vec<u8>>,
) -> Outcome<(u64, u32)> {
    let mut next = None;
    let mut ids = HashSet::new();
    // Bound catch-up after long interruptions. Never issue partial alerts.
    for _ in 0..8 {
        let bytes = request(next.as_deref())?;
        let page: Page = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        let end = history_id(&page.history_id)?;
        if end < start {
            return Err(GMAIL_HISTORY_GAP);
        }
        for record in page.history {
            let id = history_id(&record.id)?;
            if id <= start {
                continue;
            }
            if id > end {
                return Err(INVALID);
            }
            for Added { message } in record.messages_added {
                if !(1..=128).contains(&message.id.len()) {
                    return Err(INVALID);
                }
                // Gmail sometimes supplies IDs alone. The request filters by INBOX.
                if message.label_ids.is_none_or(|inbox| inbox.0)
                    && ids.insert(message.id)
                    && ids.len() > 1024
                {
                    return Err(GMAIL_HISTORY_GAP);
                }
            }
        }
        if page.next_page_token.is_none() {
            return Ok((end, ids.len() as u32));
        }
        if page.next_page_token == next {
            return Err(GMAIL_HISTORY_GAP);
        }
        next = page.next_page_token;
    }
    Err(GMAIL_HISTORY_GAP)
}

pub(super) fn poll(
    token: &str,
    previous: &mut Option<Snapshot>,
    mut fetch: impl FnMut(Endpoint<'_>) -> Outcome<Vec<u8>>,
) -> Outcome<Reading> {
    let delta = previous.map(|s| {
        additions(s.cursor, |page| {
            fetch(Endpoint::GmailHistory {
                token,
                start: s.cursor,
                page,
            })
        })
    });
    let (cursor, arrivals, reset) = match delta {
        Some(Ok((cursor, arrivals))) => (cursor, arrivals, false),
        None | Some(Err(GMAIL_HISTORY_GAP)) => {
            // A full sync for this UI is a new baseline plus the INBOX count.
            let bytes = fetch(Endpoint::GmailProfile(token))?;
            let profile: Page = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
            (history_id(&profile.history_id)?, 0, previous.is_some())
        }
        Some(Err(error)) => return Err(error),
    };
    if !reset
        && let Some(last) = previous
        && cursor == last.cursor
        && last.counted.elapsed() < INTERVAL
    {
        return Ok(Reading {
            count: last.unread,
            ..Reading::default()
        });
    }
    // Advance only after every page and the matching count succeeded, so an
    // interrupted request will retry from the last delivered update.
    let count = unread(&fetch(Endpoint::GmailUnread(token))?)?;
    *previous = Some(Snapshot {
        cursor,
        unread: count,
        counted: Instant::now(),
    });
    Ok(Reading {
        count,
        arrivals,
        reset,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service_web::NETWORK;
    use serde_json::json;

    fn snapshot() -> Option<Snapshot> {
        let mut state = None;
        let mut requests = 0;
        let first = poll("", &mut state, |request| {
            requests += 1;
            match request {
                Endpoint::GmailProfile(_) => Ok(br#"{"historyId":"10"}"#.to_vec()),
                Endpoint::GmailUnread(_) => Ok(br#"{"messagesUnread":5}"#.to_vec()),
                _ => panic!("a new session must never replay old mail"),
            }
        })
        .unwrap();
        assert_eq!(requests, 2);
        assert_eq!(
            first,
            Reading {
                count: 5,
                ..Reading::default()
            }
        );
        state
    }

    #[test]
    fn label_order_and_custom_labels_do_not_change_delivery() {
        for (labels, expected) in [
            (json!(["Label_44", "INBOX", "UNREAD"]), true),
            (json!(["IMPORTANT", "INBOX", "TRASH"]), false),
            (json!(["SPAM", "INBOX"]), false),
            (json!(["DRAFT", "Label_44", "INBOX"]), false),
            (json!(["Label_44"]), false),
            (json!([]), false),
        ] {
            assert_eq!(serde_json::from_value::<Inbox>(labels).unwrap().0, expected);
        }
        assert!(serde_json::from_value::<Inbox>(json!([false])).is_err());
    }

    #[test]
    fn deduplicates_each_new_inbox_addition_even_if_unread_total_did_not_change() {
        let mut state = snapshot();
        let update = poll("", &mut state, |request| {
            let page = match request {
                Endpoint::GmailHistory {
                    start: 10,
                    page: None,
                    ..
                } => json!({
                    "historyId":"84","nextPageToken":"second",
                    "history":[
                        {"id":"10","messagesAdded":[{"message":{"id":"old"}}]},
                        {"id":"41","messages":[{"id":"irrelevant"}],"messagesAdded":[
                            {"message":{"id":"a","labelIds":["INBOX"]}},
                            {"message":{"id":"b","labelIds":["SPAM"]}},
                            {"message":{"id":"c","labelIds":["INBOX","DRAFT"]}},
                            {"message":{"id":"d","labelIds":["INBOX","TRASH"]}},
                            {"message":{"id":"e","labelIds":["SENT"]}}
                        ]}
                    ]
                }),
                Endpoint::GmailHistory {
                    start: 10,
                    page: Some("second"),
                    ..
                } => json!({
                    "historyId":"84","history":[
                        {"id":"52","messagesAdded":[{"message":{"id":"a"}},{"message":{"id":"f"}}]},
                        {"id":"78","labelsAdded":[{"message":{"id":"moved"}}]}
                    ]
                }),
                Endpoint::GmailUnread(_) => json!({"messagesUnread":5}),
                _ => panic!("unexpected request"),
            };
            Ok(page.to_string().into_bytes())
        })
        .unwrap();
        assert_eq!(
            update,
            Reading {
                count: 5,
                arrivals: 2,
                reset: false
            }
        );
        let idle = poll("", &mut state, |request| {
            assert!(matches!(
                request,
                Endpoint::GmailHistory {
                    start: 84,
                    page: None,
                    ..
                }
            ));
            Ok(br#"{"historyId":"84"}"#.to_vec())
        })
        .unwrap();
        assert_eq!(
            idle,
            Reading {
                count: 5,
                ..Reading::default()
            }
        );
    }

    #[test]
    fn partial_failures_never_commit_a_cursor_or_emit_early_alerts() {
        let mut state = snapshot();
        for further in [true, false] {
            let result = poll("", &mut state, |request| match request {
                Endpoint::GmailHistory { page: None, .. } => {
                    let mut response = json!({
                        "historyId":"12", "history":[{"id":"12","messagesAdded":[{"message":{"id":"x"}}]}]
                    });
                    if further {
                        response["nextPageToken"] = json!("next");
                    }
                    Ok(response.to_string().into_bytes())
                }
                Endpoint::GmailHistory { page: Some(_), .. } if further => Err(NETWORK),
                Endpoint::GmailUnread(_) if !further => Err(NETWORK),
                _ => panic!("unexpected request"),
            });
            assert_eq!(result, Err(NETWORK));
            assert_eq!(state.unwrap().cursor, 10);
        }
    }

    #[test]
    fn expired_or_unbounded_history_resets_without_replaying_old_messages() {
        for stale in [true, false] {
            let mut state = snapshot();
            let mut pages = 0;
            let result = poll("", &mut state, |request| match request {
                Endpoint::GmailHistory { .. } if stale => Err(GMAIL_HISTORY_GAP),
                Endpoint::GmailHistory { .. } => {
                    pages += 1;
                    Ok(json!({"historyId":"50","nextPageToken":pages.to_string()})
                        .to_string()
                        .into_bytes())
                }
                Endpoint::GmailProfile(_) => Ok(br#"{"historyId":"70"}"#.to_vec()),
                Endpoint::GmailUnread(_) => Ok(br#"{"messagesUnread":18}"#.to_vec()),
                _ => panic!("unexpected request"),
            });
            assert_eq!(pages, if stale { 0 } else { 8 });
            assert_eq!(
                result,
                Ok(Reading {
                    count: 18,
                    arrivals: 0,
                    reset: true
                })
            );
            assert_eq!(state.unwrap().cursor, 70);
        }
    }

    #[test]
    fn missing_or_malformed_ids_never_advance_the_cursor() {
        for raw in [
            r#"{}"#,
            r#"{"historyId":"-1"}"#,
            r#"{"historyId":"18446744073709551616"}"#,
            r#"{"historyId":"12","history":[{"id":"11","messagesAdded":[{"message":{}}]}]}"#,
            r#"{"historyId":"12","history":[{"id":"13"}]}"#,
        ] {
            let mut state = snapshot();
            assert_eq!(
                poll("", &mut state, |_| Ok(raw.as_bytes().to_vec())),
                Err(INVALID)
            );
            assert_eq!(state.unwrap().cursor, 10);
        }
    }
}
