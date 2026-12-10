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
use std::time::{Duration, Instant};

use uuid::Uuid;

/// Most play sessions remembered at once; expired ones go first, then the oldest.
const MAX_PLAY_SESSIONS: usize = 512;

/// Most play sessions kept per user, so one account cannot push out everyone else's.
const MAX_PLAY_SESSIONS_PER_USER: usize = 32;

/// A session is useless once its stream ticket has expired (`STREAM_TICKET_TTL_SECONDS`).
const PLAY_SESSION_TTL: Duration =
    Duration::from_secs(crate::auth::STREAM_TICKET_TTL_SECONDS.unsigned_abs());

#[derive(Debug, Clone)]
struct PlaySession {
    user_id: Uuid,
    opened_at: Instant,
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
    /// Remember a new play session of `user_id` for `item_id` (and its `file_ids`) and
    /// return its id.
    pub fn open(&self, user_id: Uuid, item_id: Uuid, file_ids: &[Uuid], ticket: String) -> Uuid {
        let id = Uuid::new_v4();
        let mut allowed_ids = Vec::with_capacity(file_ids.len() + 1);
        allowed_ids.push(item_id);
        allowed_ids.extend_from_slice(file_ids);
        let now = Instant::now();
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let inner = &mut *inner;
        // Forget expired sessions first; they can no longer start a stream anyway.
        let sessions = &mut inner.sessions;
        inner.order.retain(|old| {
            let alive = sessions
                .get(old)
                .is_some_and(|s| now.duration_since(s.opened_at) < PLAY_SESSION_TTL);
            if !alive {
                sessions.remove(old);
            }
            alive
        });
        // Then this user's oldest past their share, then the oldest of all.
        let mine: Vec<Uuid> = inner
            .order
            .iter()
            .copied()
            .filter(|old| {
                inner
                    .sessions
                    .get(old)
                    .is_some_and(|s| s.user_id == user_id)
            })
            .collect();
        if mine.len() >= MAX_PLAY_SESSIONS_PER_USER {
            for old in &mine[..=mine.len() - MAX_PLAY_SESSIONS_PER_USER] {
                inner.sessions.remove(old);
            }
            let sessions = &inner.sessions;
            inner.order.retain(|old| sessions.contains_key(old));
        }
        while inner.order.len() >= MAX_PLAY_SESSIONS {
            if let Some(old) = inner.order.pop_front() {
                inner.sessions.remove(&old);
            }
        }
        inner.sessions.insert(
            id,
            PlaySession {
                user_id,
                opened_at: now,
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
        let id = sessions.open(Uuid::new_v4(), item, &[file], "ticket".to_owned());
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
    fn one_user_keeps_only_their_latest_sessions() {
        let sessions = PlaySessions::default();
        let (me, other_user, item) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let theirs = sessions.open(other_user, item, &[], "t".to_owned());
        let first = sessions.open(me, item, &[], "t0".to_owned());
        let mut last = first;
        for _ in 0..MAX_PLAY_SESSIONS {
            last = sessions.open(me, item, &[], "t".to_owned());
        }
        assert_eq!(sessions.ticket_for(first, item), None);
        assert!(sessions.ticket_for(last, item).is_some());
        // Another user's session survives one account opening many.
        assert!(sessions.ticket_for(theirs, item).is_some());
        let inner = sessions.inner.lock().unwrap();
        assert_eq!(inner.sessions.len(), MAX_PLAY_SESSIONS_PER_USER + 1);
        assert_eq!(inner.order.len(), inner.sessions.len());
    }

    #[test]
    fn oldest_session_is_forgotten_past_the_cap() {
        let sessions = PlaySessions::default();
        let item = Uuid::new_v4();
        let first = sessions.open(Uuid::new_v4(), item, &[], "t0".to_owned());
        for _ in 0..MAX_PLAY_SESSIONS {
            sessions.open(Uuid::new_v4(), item, &[], "t".to_owned());
        }
        assert_eq!(sessions.ticket_for(first, item), None);
        let inner = sessions.inner.lock().unwrap();
        assert_eq!(inner.sessions.len(), MAX_PLAY_SESSIONS);
        assert_eq!(inner.order.len(), MAX_PLAY_SESSIONS);
    }
}
