-- Bumped whenever a user's password changes (by themselves or by an admin), so every
-- session token signed before the change stops working. Tokens carry the epoch they
-- were signed with; a mismatch is rejected like an expired token.
ALTER TABLE users ADD COLUMN session_epoch INTEGER NOT NULL DEFAULT 0;
