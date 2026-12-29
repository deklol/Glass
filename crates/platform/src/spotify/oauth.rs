use super::{Outcome, http};
use crate::service_web::{Proof, loopback::Loopback};
use std::sync::atomic::AtomicBool;
const LOOPBACK: &str = "Cannot receive Spotify sign-in on 127.0.0.1:43817.";

pub(super) struct SignInUrl(String);

fn scopes(playback: bool) -> &'static str {
    if playback {
        "playlist-read-private%20playlist-read-collaborative%20user-modify-playback-state%20user-read-playback-state"
    } else {
        "playlist-read-private%20playlist-read-collaborative"
    }
}

pub(super) struct Login {
    listener: Loopback,
    client: String,
    proof: Proof,
}

impl Login {
    pub(super) fn new(client: &str) -> Outcome<Self> {
        if !super::valid_client_id(client) {
            return Err("Enter the 32-character Spotify client ID.");
        }
        let proof = Proof::new()?;
        let listener = Loopback::bind(43817, "/callback", LOOPBACK)?;
        debug_assert_eq!(
            listener.redirect(),
            super::REDIRECT_URI.replace(':', "%3A").replace('/', "%2F")
        );
        Ok(Self {
            listener,
            client: client.to_owned(),
            proof,
        })
    }

    pub(super) fn url(&self, playback: bool) -> SignInUrl {
        SignInUrl(format!(
            "https://accounts.spotify.com/authorize?client_id={}&response_type=code\
             &redirect_uri={}&scope={}\
             &state={}&code_challenge_method=S256&code_challenge={}",
            self.client,
            self.listener.redirect(),
            scopes(playback),
            self.listener.state(),
            self.proof.challenge,
        ))
    }

    pub(super) fn authorize(self, cancel: &AtomicBool) -> Outcome<serde_json::Value> {
        let redirect = self.listener.redirect();
        let code = self.listener.wait(cancel)?;
        let form = format!(
            "grant_type=authorization_code&client_id={}&redirect_uri={redirect}&code={code}&code_verifier={}",
            self.client, self.proof.verifier,
        );
        http::exchange(&form, cancel)
    }
}

pub(super) fn open(url: &SignInUrl) -> Outcome<()> {
    crate::public_web::open_account_link(&url.0)
        .then_some(())
        .ok_or("Could not open the Spotify sign-in page.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_playback_consent_requests_player_state_and_control() {
        assert_eq!(
            scopes(false),
            "playlist-read-private%20playlist-read-collaborative"
        );
        assert_eq!(
            scopes(true),
            format!(
                "{}%20{}%20{}",
                scopes(false),
                super::super::PLAYBACK_SCOPE,
                super::super::STATE_SCOPE
            )
        );
    }

    #[test]
    fn redirect_matches_the_registered_loopback_address() {
        assert_eq!(
            super::super::REDIRECT_URI,
            "http://127.0.0.1:43817/callback"
        );
    }
}
