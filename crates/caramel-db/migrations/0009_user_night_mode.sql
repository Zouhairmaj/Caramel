-- Per-user preference controlling whether virtual Night Mode / Clear Dialogue audio tracks
-- are advertised in Web REST and Jellyfin responses (CAR-89). Enabled by default so users
-- immediately see the virtual track and can hide it from their profile if desired.
ALTER TABLE users ADD COLUMN show_night_mode_tracks INTEGER NOT NULL DEFAULT 1;
