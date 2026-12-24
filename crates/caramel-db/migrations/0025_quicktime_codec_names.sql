-- Uncompressed sound and ProRes in QuickTime files, and ALAC and ProRes in Matroska files, were
-- stored under the raw code of the file ("sowt"), which says neither what the samples are nor
-- that the server converts them (and a wrong channel count for "lpcm").
-- Read those files again at the next scan, as in 0007; the others keep what is known of them.
UPDATE media_files SET modified_at = '1970-01-01T00:00:00.000000Z'
WHERE id IN (
    SELECT media_file_id FROM media_tracks
    WHERE lower(trim(codec)) IN (
        'sowt', 'twos', 'in24', 'in32', 'fl32', 'fl64', 'lpcm', 'raw', 'none', 'alaw', 'ulaw',
        'ipcm', 'fpcm', 'apco', 'apcs', 'apcn', 'apch', 'ap4h', 'ap4x', 'v_prores', 'a_alac'
    )
);
