//! Play sessions handed out by `PlaybackInfo`, so a video request that carries only its
//! `PlaySessionId` can be authorized (`CAR-216`).
//!
//! The Kodi add-on JellyCon asks for `/Videos/{id}/stream?static=True&PlaySessionId=…&
//! MediaSourceId=…` with no token: Jellyfin serves its video streams without sign-in, Caramel
//! does not. The `PlaySessionId` keeps Jellyfin's shape (32 hex digits, so no app sees a
//! change) and maps, in memory, to the stream ticket signed for the item and to the ids the
//! URL may name (the item and its files). The ticket is checked again on every request, so
//! signing out everywhere (session epoch) or the ticket's 12 h expiry still cut playback.
//! The map is bounded and forgotten on restart: an app calls `PlaybackInfo` before each play.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use uuid::Uuid;

/// Most play sessions remembered at once; the oldest is forgotten first.
const MAX_PLAY_SESSIONS: usize = 512;

#[derive(Debug, Clone)]
struct PlaySession {
    item_id: Uuid,
    /// Ids a stream URL may name for this session: the item and each of its files.
    allowed_ids: Vec<Uuid>,
    /// Stream ticket signed for `item_id` (see `crate::auth::issue_stream_ticket`).
    ticket: String,
}

#[derive(Debug, Default)]
struct Inner {
    sessions: HashMap<Uuid, PlaySession>,
    order: VecDeque<Uuid>,
}

/// Bounded map from `PlaySessionId` to the signed stream ticket of its item.
#[derive(Debug, Default)]
pub struct PlaySessions {
    inner: Mutex<Inner>,
}

impl PlaySessions {
    /// Remember a new play session for `item_id` (and its `file_ids`) and return its id.
    pub fn open(&self, item_id: Uuid, file_ids: &[Uuid], ticket: String) -> Uuid {
        let id = Uuid::new_v4();
        let mut allowed_ids = Vec::with_capacity(file_ids.len() + 1);
        allowed_ids.push(item_id);
        allowed_ids.extend_from_slice(file_ids);
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while inner.order.len() >= MAX_PLAY_SESSIONS {
            if let Some(old) = inner.order.pop_front() {
                inner.sessions.remove(&old);
            }
        }
        inner.sessions.insert(
            id,
            PlaySession {
                item_id,
                allowed_ids,
                ticket,
            },
        );
        inner.order.push_back(id);
        id
    }

    /// The item and its signed ticket when `play_session_id` is known and the URL names
    /// `requested_id` (the item or one of its files). The caller still verifies the ticket.
    pub fn ticket_for(&self, play_session_id: Uuid, requested_id: Uuid) -> Option<(Uuid, String)> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let session = inner.sessions.get(&play_session_id)?;
        session
            .allowed_ids
            .contains(&requested_id)
            .then(|| (session.item_id, session.ticket.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_session_names_only_its_item_and_files() {
        let sessions = PlaySessions::default();
        let (item, file, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let id = sessions.open(item, &[file], "ticket".to_owned());
        assert_eq!(
            sessions.ticket_for(id, item),
            Some((item, "ticket".to_owned()))
        );
        assert_eq!(
            sessions.ticket_for(id, file),
            Some((item, "ticket".to_owned()))
        );
        assert_eq!(sessions.ticket_for(id, other), None);
        assert_eq!(sessions.ticket_for(Uuid::new_v4(), item), None);
    }

    #[test]
    fn oldest_session_is_forgotten_past_the_cap() {
        let sessions = PlaySessions::default();
        let item = Uuid::new_v4();
        let first = sessions.open(item, &[], "t0".to_owned());
        for _ in 0..MAX_PLAY_SESSIONS {
            sessions.open(item, &[], "t".to_owned());
        }
        assert_eq!(sessions.ticket_for(first, item), None);
        assert_eq!(
            sessions.inner.lock().unwrap().sessions.len(),
            MAX_PLAY_SESSIONS
        );
    }
}
