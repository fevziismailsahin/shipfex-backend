-- Public-facing warehouse / service locations editable by SUPERADMIN
-- Used by marketing pages (Home/Contact) to render the interactive map.

CREATE TABLE IF NOT EXISTS public_locations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL REFERENCES tenants(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    city TEXT NOT NULL,
    region TEXT,
    country TEXT NOT NULL DEFAULT 'USA',
    lat DOUBLE PRECISION NOT NULL,
    lng DOUBLE PRECISION NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    sort_order INT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_public_locations_tenant_active_sort
  ON public_locations(tenant_id, is_active, sort_order);

-- Seed a few default locations if table is empty (admin can edit/remove)
DO $$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM public_locations) THEN
    INSERT INTO public_locations (tenant_id, name, city, region, country, lat, lng, is_active, sort_order)
    VALUES
      ('00000000-0000-0000-0000-000000000001', 'Los Angeles Fulfillment Center', 'Los Angeles', 'CA', 'USA', 34.0522, -118.2437, TRUE, 10),
      ('00000000-0000-0000-0000-000000000001', 'New York Fulfillment Center', 'New York', 'NY', 'USA', 40.7128, -74.0060, TRUE, 20),
      ('00000000-0000-0000-0000-000000000001', 'Chicago Fulfillment Center', 'Chicago', 'IL', 'USA', 41.8781, -87.6298, TRUE, 30),
      ('00000000-0000-0000-0000-000000000001', 'Dallas Fulfillment Center', 'Dallas', 'TX', 'USA', 32.7767, -96.7970, TRUE, 40),
      ('00000000-0000-0000-0000-000000000001', 'Atlanta Fulfillment Center', 'Atlanta', 'GA', 'USA', 33.7490, -84.3880, TRUE, 50),
      ('00000000-0000-0000-0000-000000000001', 'Seattle Fulfillment Center', 'Seattle', 'WA', 'USA', 47.6062, -122.3321, TRUE, 60);
  END IF;
END $$;
