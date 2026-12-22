//! What the automatic subtitle downloads already looked for (`CAR-169`).

use std::collections::HashMap;

use caramel_core::CaramelResult;
use chrono::{DateTime, Utc};
use sqlx::Row;
use uuid::Uuid;

use crate::Database;
use crate::repo::{fmt_ts, map_sqlx_err, parse_ts, parse_uuid};

/// How often one language was looked for, for one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoSubtitleLookup {
    /// Those that asked every service.
    pub lookups: u32,
    pub last_lookup_at: DateTime<Utc>,
    /// A subtitle was found and saved: nothing more to look for.
    pub saved: bool,
}

impl Database {
    /// Files of films and episodes Caramel first saw at `since` or later, newest first.
    pub async fn list_playable_files_added_since(
        &self,
        since: DateTime<Utc>,
    ) -> CaramelResult<Vec<Uuid>> {
        let rows = sqlx::query(
            "SELECT f.id FROM media_files f JOIN media_items i ON i.id = f.media_item_id \
             WHERE f.created_at >= ?1 AND i.kind IN ('movie', 'episode') \
             ORDER BY f.created_at DESC, f.id",
        )
        .bind(fmt_ts(since))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        rows.iter()
            .map(|row| {
                let id: String = row.try_get("id").map_err(map_sqlx_err)?;
                parse_uuid(&id, "media_files.id")
            })
            .collect()
    }

    /// The lookups made for one file, by language.
    pub async fn auto_subtitle_lookups(
        &self,
        media_file_id: Uuid,
    ) -> CaramelResult<HashMap<String, AutoSubtitleLookup>> {
        let rows = sqlx::query(
            "SELECT language, lookups, last_lookup_at, saved FROM auto_subtitle_lookups \
             WHERE media_file_id = ?1",
        )
        .bind(media_file_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        rows.iter()
            .map(|row| {
                let at: String = row.try_get("last_lookup_at").map_err(map_sqlx_err)?;
                Ok((
                    row.try_get("language").map_err(map_sqlx_err)?,
                    AutoSubtitleLookup {
                        lookups: row.try_get("lookups").map_err(map_sqlx_err)?,
                        last_lookup_at: parse_ts(&at, "auto_subtitle_lookups.last_lookup_at")?,
                        saved: row.try_get("saved").map_err(map_sqlx_err)?,
                    },
                ))
            })
            .collect()
    }

    /// Notes a lookup for a file and a language. One that is not `counted` only delays the
    /// next. Does nothing for a file no longer in the library.
    pub async fn note_auto_subtitle_lookup(
        &self,
        media_file_id: Uuid,
        language: &str,
        at: DateTime<Utc>,
        saved: bool,
        counted: bool,
    ) -> CaramelResult<()> {
        sqlx::query(
            "INSERT INTO auto_subtitle_lookups \
             (media_file_id, language, lookups, last_lookup_at, saved) \
             SELECT id, ?2, ?5, ?3, ?4 FROM media_files WHERE id = ?1 \
             ON CONFLICT(media_file_id, language) DO UPDATE SET \
             lookups = lookups + excluded.lookups, last_lookup_at = excluded.last_lookup_at, \
             saved = excluded.saved",
        )
        .bind(media_file_id.to_string())
        .bind(language)
        .bind(fmt_ts(at))
        .bind(saved)
        .bind(i64::from(counted))
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }
}
