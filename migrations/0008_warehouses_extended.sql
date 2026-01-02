-- Extend warehouses to store richer facility metadata for SUPERADMIN management.
-- Safe to re-run.

ALTER TABLE warehouses
    ADD COLUMN IF NOT EXISTS code TEXT,
    ADD COLUMN IF NOT EXISTS address_line_1 TEXT,
    ADD COLUMN IF NOT EXISTS address_line_2 TEXT,
    ADD COLUMN IF NOT EXISTS city TEXT,
    ADD COLUMN IF NOT EXISTS region TEXT,
    ADD COLUMN IF NOT EXISTS country TEXT,
    ADD COLUMN IF NOT EXISTS postal_code TEXT,
    ADD COLUMN IF NOT EXISTS lat DOUBLE PRECISION,
    ADD COLUMN IF NOT EXISTS lng DOUBLE PRECISION,
    ADD COLUMN IF NOT EXISTS area_m2 INTEGER,
    ADD COLUMN IF NOT EXISTS workers_count INTEGER,
    ADD COLUMN IF NOT EXISTS cold_chain_supported BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

-- Keep updated_at current.
DO $do$
BEGIN
    CREATE OR REPLACE FUNCTION set_updated_at_warehouses()
    RETURNS TRIGGER AS $fn$
    BEGIN
        NEW.updated_at = now();
        RETURN NEW;
    END;
    $fn$ LANGUAGE plpgsql;

    CREATE TRIGGER warehouses_set_updated_at
    BEFORE UPDATE ON warehouses
    FOR EACH ROW
    EXECUTE FUNCTION set_updated_at_warehouses();
EXCEPTION
    WHEN duplicate_object THEN null;
END
$do$;

-- Optional uniqueness for a warehouse code within a tenant.
DO $do$
BEGIN
    ALTER TABLE warehouses
        ADD CONSTRAINT warehouses_tenant_code_unique UNIQUE (tenant_id, code);
EXCEPTION
    WHEN duplicate_object THEN null;
END
$do$;
