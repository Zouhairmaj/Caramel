-- Add optional title logo artwork path (transparent WebP cached from local clearlogo or TMDB images.logos)
ALTER TABLE media_items ADD COLUMN logo_path TEXT;
