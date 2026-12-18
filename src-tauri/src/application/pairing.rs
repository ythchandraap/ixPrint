use crate::application::state::AppState;
use crate::domain::auth;
use crate::shared::sync::LockExt;
use futures::channel::oneshot;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use uuid::Uuid;

const CHALLENGE_TTL: Duration = Duration::from_secs(60);
pub const CONSENT_TIMEOUT: Duration = Duration::from_secs(60);

pub enum Consent<'a> {
    Connect(&'a str),
    Media {
        app: &'a str,
        name: &'a str,
        from: &'a str,
        to: &'a str,
    },
}

type Reply = Box<dyn FnOnce(bool) + Send>;
type Prompt = dyn Fn(Consent<'_>, Reply) + Send + Sync;

pub struct Pairing {
    prompt: Box<Prompt>,
    challenges: Mutex<HashMap<String, (String, Instant)>>,
    last_prompt: Mutex<Option<(Instant, Weak<()>)>>,
}

pub enum ConsentError {
    Invalid,
    Busy,
}

impl Pairing {
    pub fn new(prompt: impl Fn(Consent<'_>, Reply) + Send + Sync + 'static) -> Self {
        Self {
            prompt: Box::new(prompt),
            challenges: Mutex::default(),
            last_prompt: Mutex::default(),
        }
    }

    pub fn challenge(&self, origin: &str) -> Option<String> {
        let mut pending = self.challenges.lock_safe();
        pending.retain(|_, (_, issued)| issued.elapsed() < CHALLENGE_TTL);
        if pending.len() >= 128 {
            return None;
        }
        let nonce = Uuid::new_v4().simple().to_string();
        pending.insert(nonce.clone(), (origin.to_owned(), Instant::now()));
        Some(nonce)
    }

    pub fn request(&self, origin: &str, nonce: &str) -> Result<oneshot::Receiver<bool>, ConsentError> {
        let (expected, issued) = self.challenges.lock_safe().remove(nonce).ok_or(ConsentError::Invalid)?;
        if expected != origin || issued.elapsed() >= CHALLENGE_TTL {
            return Err(ConsentError::Invalid);
        }
        self.confirm(Consent::Connect(origin))
    }

    pub fn confirm(&self, request: Consent<'_>) -> Result<oneshot::Receiver<bool>, ConsentError> {
        let mut last = self.last_prompt.lock_safe();
        if last
            .as_ref()
            .is_some_and(|(time, open)| open.upgrade().is_some() || time.elapsed() < Duration::from_secs(10))
        {
            return Err(ConsentError::Busy);
        }
        // A native dialog can outlive the HTTP request. Keep the slot until it closes.
        let dialog = Arc::new(());
        *last = Some((Instant::now(), Arc::downgrade(&dialog)));
        drop(last);
        let (send, receive) = oneshot::channel();
        (self.prompt)(
            request,
            Box::new(move |answer| {
                drop(dialog);
                let _ = send.send(answer);
            }),
        );
        Ok(receive)
    }
}

pub fn grant(state: &AppState, origin: &str) -> Result<String, String> {
    let secret = format!("ixp_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let hash = auth::hash(&secret);
    state.config.update(&mut |config| {
        if !config.bridge_enabled {
            return Err("Bridge disabled".into());
        }
        config.paired_apps.insert(origin.into(), hash.clone());
        Ok(())
    })?;
    Ok(secret)
}

pub fn revoke(state: &AppState, origin: &str) -> Result<(), String> {
    state.config.update(&mut |config| {
        config.paired_apps.remove(origin);
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_challenge_never_opens_a_dialog() {
        let pairing = Pairing::new(|_, _| panic!("unexpected prompt"));
        let site = "https://example.org";
        let nonce = pairing.challenge(site).unwrap();
        pairing.challenges.lock_safe().get_mut(&nonce).unwrap().1 = Instant::now() - CHALLENGE_TTL;
        assert!(matches!(pairing.request(site, &nonce), Err(ConsentError::Invalid)));
    }
}
