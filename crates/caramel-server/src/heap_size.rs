//! Rough count of the heap bytes a value holds, so the in-memory caches can keep to a byte
//! budget instead of a number of entries (`CAR-344`). A count, not a measure: it adds the
//! buffers a value owns (string and vector capacities, map slots) and leaves out what the
//! allocator adds around them. The tests check it against the bytes really allocated.

use std::collections::HashMap;
use std::mem::size_of;

use axum::body::Bytes;
use caramel_core::MediaItem;
use uuid::Uuid;

use crate::dto::{
    ArtPaletteDto, AudioTrackDto, CastMemberDto, MediaSummaryDto, SubtitleTrackDto,
    TechnicalSpecsDto,
};

/// Heap bytes owned by a value, not counting the value itself.
pub trait HeapSize {
    fn heap_size(&self) -> usize;
}

/// Values that own nothing on the heap.
macro_rules! no_heap {
    ($($t:ty),* $(,)?) => {
        $(impl HeapSize for $t {
            fn heap_size(&self) -> usize {
                0
            }
        })*
    };
}

no_heap!(u8, u32, Uuid, ArtPaletteDto);

impl HeapSize for String {
    fn heap_size(&self) -> usize {
        self.capacity()
    }
}

impl HeapSize for Bytes {
    fn heap_size(&self) -> usize {
        self.len()
    }
}

impl<T: HeapSize> HeapSize for Option<T> {
    fn heap_size(&self) -> usize {
        self.as_ref().map_or(0, HeapSize::heap_size)
    }
}

impl<T: HeapSize> HeapSize for Vec<T> {
    fn heap_size(&self) -> usize {
        self.capacity() * size_of::<T>() + self.iter().map(HeapSize::heap_size).sum::<usize>()
    }
}

impl<K: HeapSize, V: HeapSize, S> HeapSize for HashMap<K, V, S> {
    fn heap_size(&self) -> usize {
        // hashbrown keeps one control byte per slot next to each (key, value) slot.
        let slots = self.capacity() * (size_of::<K>() + size_of::<V>() + 1);
        slots
            + self
                .iter()
                .map(|(k, v)| k.heap_size() + v.heap_size())
                .sum::<usize>()
    }
}

impl HeapSize for MediaItem {
    fn heap_size(&self) -> usize {
        self.title.heap_size()
            + self.sort_title.heap_size()
            + self.original_title.heap_size()
            + self.overview.heap_size()
            + self.tagline.heap_size()
            + self.imdb_id.heap_size()
            + self.poster_path.heap_size()
            + self.backdrop_path.heap_size()
            + self.logo_path.heap_size()
            + self.release_date.heap_size()
    }
}

impl HeapSize for TechnicalSpecsDto {
    fn heap_size(&self) -> usize {
        self.video_codec.heap_size()
            + self.audio_format.heap_size()
            + self.audio_channels.heap_size()
            + self.container.heap_size()
            + self.file_path.heap_size()
            + self.resolution_range.heap_size()
    }
}

impl HeapSize for AudioTrackDto {
    fn heap_size(&self) -> usize {
        self.id.heap_size()
            + self.language.heap_size()
            + self.language_code.heap_size()
            + self.codec.heap_size()
            + self.channels.heap_size()
            + self.title.heap_size()
    }
}

impl HeapSize for SubtitleTrackDto {
    fn heap_size(&self) -> usize {
        self.language.heap_size()
            + self.language_code.heap_size()
            + self.format.heap_size()
            + self.title.heap_size()
    }
}

impl HeapSize for CastMemberDto {
    fn heap_size(&self) -> usize {
        self.name.heap_size()
            + self.character.heap_size()
            + self.initials.heap_size()
            + self.photo_url.heap_size()
    }
}

impl HeapSize for MediaSummaryDto {
    fn heap_size(&self) -> usize {
        self.title.heap_size()
            + self.sort_title.heap_size()
            + self.tagline.heap_size()
            + self.release_date.heap_size()
            + self.rating.heap_size()
            + self.genres.heap_size()
            + self.synopsis.heap_size()
            + self.overview.heap_size()
            + self.added_at.heap_size()
            + self.collection_ids.heap_size()
            + self.poster_url.heap_size()
            + self.backdrop_url.heap_size()
            + self.logo_url.heap_size()
            + self.stream_url.heap_size()
            + self.hls_url.heap_size()
            + self.transcode_url.heap_size()
            + self.art.heap_size()
            + self.specs.heap_size()
            + self.audio_tracks.heap_size()
            + self.subtitle_tracks.heap_size()
            + self.cast.heap_size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_vectors_and_maps_count_their_buffers() {
        assert_eq!(String::with_capacity(40).heap_size(), 40);
        assert_eq!(Some(String::with_capacity(8)).heap_size(), 8);
        assert_eq!(None::<String>.heap_size(), 0);
        let words = vec!["ab".to_owned(), "cde".to_owned()];
        assert_eq!(
            words.heap_size(),
            words.capacity() * size_of::<String>() + 2 + 3
        );
        let mut map = HashMap::new();
        map.insert(Uuid::nil(), vec!["Drama".to_owned()]);
        assert!(map.heap_size() >= size_of::<Uuid>() + size_of::<Vec<String>>() + 5);
        assert_eq!(Bytes::from_static(b"gzip").heap_size(), 4);
    }
}
