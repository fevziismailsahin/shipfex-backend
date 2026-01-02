-- Add JSONB metadata to warehouses for canonical warehouse model extensions.
-- This keeps core columns searchable while allowing Amazon-scale detail.

ALTER TABLE warehouses
    ADD COLUMN IF NOT EXISTS metadata JSONB NOT NULL DEFAULT '{}'::jsonb;
