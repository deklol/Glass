use super::{
    Outcome, PAGE_SIZE, Session,
    tracks::{Page, SONGS_PER_PAGE},
};
use crate::service_web::Endpoint;
use serde_json::Value;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

pub(super) fn exchange(form: &str, cancel: &AtomicBool) -> Outcome<Value> {
    request(
        Endpoint::SpotifyToken(form),
        Instant::now() + Duration::from_secs(15),
        cancel,
    )
}

pub(super) fn playlists(
    token: &str,
    offset: usize,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Outcome<Value> {
    request(
        Endpoint::SpotifyPlaylists {
            token,
            offset,
            limit: PAGE_SIZE,
        },
        deadline,
        cancel,
    )
}

pub(super) fn songs(
    session: &Session,
    id: &str,
    offset: usize,
    cancel: &AtomicBool,
) -> Outcome<Page> {
    let json = request(
        Endpoint::SpotifyItems {
            token: &session.token,
            id,
            offset,
            limit: SONGS_PER_PAGE,
        },
        session.deadline(),
        cancel,
    )?;
    Page::parse(&json, offset)
}

pub(super) fn play(session: &Session, body: &str, cancel: &AtomicBool) -> Outcome<()> {
    Endpoint::SpotifyPlay {
        token: &session.token,
        body,
    }
    .send(session.deadline(), cancel)
    .map(drop)
}

fn request(endpoint: Endpoint<'_>, deadline: Instant, cancel: &AtomicBool) -> Outcome<Value> {
    let bytes = endpoint.send(deadline, cancel)?;
    serde_json::from_slice(&bytes).map_err(|_| super::INVALID)
}
