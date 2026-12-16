//! BlurHashes of the cached pictures (`CAR-343`).

use caramel_core::CaramelResult;
use sqlx::Row;

use crate::Database;
use crate::repo::map_sqlx_err;

/// One picture of the artwork cache and its BlurHash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkBlurHash {
    /// File name in the artwork cache, such as `<media_id>_poster.jpg`.
    pub file: String,
    /// Modification time of the file, in milliseconds since 1970, when the hash was computed.
    pub modified_ms: i64,
    pub blurhash: String,
}

impl Database {
    /// Every BlurHash saved, in no particular order.
    pub async fn list_artwork_blurhashes(&self) -> CaramelResult<Vec<ArtworkBlurHash>> {
        let rows = sqlx::query("SELECT file, modified_ms, blurhash FROM artwork_blurhashes")
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        rows.iter()
            .map(|row| {
                Ok(ArtworkBlurHash {
                    file: row.try_get("file").map_err(map_sqlx_err)?,
                    modified_ms: row.try_get("modified_ms").map_err(map_sqlx_err)?,
                    blurhash: row.try_get("blurhash").map_err(map_sqlx_err)?,
                })
            })
            .collect()
    }

    /// Save the BlurHash of a picture, replacing the one of an older version of the file.
    pub async fn save_artwork_blurhash(&self, entry: &ArtworkBlurHash) -> CaramelResult<()> {
        sqlx::query(
            "INSERT INTO artwork_blurhashes (file, modified_ms, blurhash) VALUES (?1, ?2, ?3) \
             ON CONFLICT(file) DO UPDATE SET \
             modified_ms = excluded.modified_ms, blurhash = excluded.blurhash",
        )
        .bind(&entry.file)
        .bind(entry.modified_ms)
        .bind(&entry.blurhash)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx_err)?;
        Ok(())
    }

    /// Forget the BlurHash of a picture that left the artwork cache.
    pub async fn delete_artwork_blurhash(&self, file: &str) -> CaramelResult<()> {
        sqlx::query("DELETE FROM artwork_blurhashes WHERE file = ?1")
            .bind(file)
            .execute(&self.pool)
            .await
            .map_err(map_sqlx_err)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_saved_blurhash_is_listed_replaced_and_forgotten() {
        let db = Database::connect_in_memory().await.expect("db");
        let mut entry = ArtworkBlurHash {
            file: "a_poster.jpg".to_owned(),
            modified_ms: 1,
            blurhash: "LEHV6nWB2yk8pyo0adR*.7kCMdnj".to_owned(),
        };
        db.save_artwork_blurhash(&entry).await.expect("save");
        entry.modified_ms = 2;
        entry.blurhash = "TFHV6nWB2yk8pyo0adR*.7kCMdnj".to_owned();
        db.save_artwork_blurhash(&entry).await.expect("replace");
        assert_eq!(
            db.list_artwork_blurhashes().await.expect("list"),
            [entry.clone()]
        );
        db.delete_artwork_blurhash(&entry.file)
            .await
            .expect("delete");
        assert!(db.list_artwork_blurhashes().await.expect("list").is_empty());
    }
}
