-- Preserve incoming foreign keys and historical CHECKs as schema markers.
ALTER TABLE cluster_settings RENAME COLUMN payload_format TO legacy_format;
ALTER TABLE cluster_settings ADD COLUMN payload_format TEXT NOT NULL DEFAULT 'development_plaintext_v1'
 CHECK(payload_format IN ('development_plaintext_v1','mdch_xchacha20poly1305_v1'));
ALTER TABLE cluster_settings ADD COLUMN key_id TEXT CHECK(
 (payload_format='development_plaintext_v1' AND key_id IS NULL) OR
 (payload_format='mdch_xchacha20poly1305_v1' AND storage_mode='remote_cluster'
 AND key_id IS NOT NULL AND length(key_id)=64 AND key_id NOT GLOB '*[^0-9a-f]*'));
ALTER TABLE chunk_generations RENAME COLUMN payload_format TO legacy_format;
ALTER TABLE chunk_generations ADD COLUMN payload_format TEXT NOT NULL DEFAULT 'development_plaintext_v1'
 CHECK(payload_format IN ('development_plaintext_v1','mdch_xchacha20poly1305_v1'));
CREATE TRIGGER fixed_cluster_security BEFORE UPDATE OF payload_format,key_id ON cluster_settings
BEGIN SELECT RAISE(ABORT,'immutable cluster security policy'); END;
CREATE TRIGGER matching_generation_format BEFORE INSERT ON chunk_generations
WHEN NEW.payload_format IS NOT (SELECT payload_format FROM cluster_settings WHERE id=1)
BEGIN SELECT RAISE(ABORT,'incompatible generation format'); END;
CREATE TRIGGER fixed_generation_format BEFORE UPDATE OF payload_format ON chunk_generations
BEGIN SELECT RAISE(ABORT,'immutable generation format'); END;
