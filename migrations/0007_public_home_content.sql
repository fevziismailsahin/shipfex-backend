-- Public-facing marketing homepage content editable by SUPERADMIN
-- Used by marketing Home page to render hero/stats/services/benefits/cta from DB.

CREATE TABLE IF NOT EXISTS public_home_content (
    tenant_id UUID PRIMARY KEY REFERENCES tenants(id) ON DELETE CASCADE,
    content JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_public_home_content_tenant ON public_home_content(tenant_id);

-- Seed default homepage content for the default tenant if missing
INSERT INTO public_home_content (tenant_id, content)
SELECT
  '00000000-0000-0000-0000-000000000001',
  $$
  {
    "hero": {
      "title": "Professional Fulfillment & Logistics for E-Commerce Success",
      "subtitle": "Streamline your operations with our comprehensive warehouse, FBA prep, and shipping services across North America. Scale your business with confidence.",
      "primaryCta": { "label": "Get Started", "href": "/signup" },
      "secondaryCta": { "label": "View Pricing", "href": "/pricing" }
    },
    "stats": [
      { "label": "Orders fulfilled", "value": "2.4M+" },
      { "label": "Warehouses", "value": "12" },
      { "label": "Client satisfaction", "value": "98%" },
      { "label": "Countries served", "value": "40+" }
    ],
    "servicesSection": {
      "title": "Our Services",
      "subtitle": "Comprehensive logistics solutions tailored for e-commerce businesses"
    },
    "services": [
      { "title": "Amazon FBA", "desc": "Full prep, labeling, and direct shipping to Amazon warehouses", "icon": "📦", "link": "/services/amazon-fba" },
      { "title": "Amazon FBM", "desc": "Store, pick, pack, and ship orders directly to customers", "icon": "🚚", "link": "/services/amazon-fbm" },
      { "title": "Dropshipping", "desc": "Seamless order fulfillment for your online store", "icon": "🛒", "link": "/services/dropshipping" },
      { "title": "Logistics", "desc": "End-to-end supply chain management and transportation", "icon": "🌍", "link": "/services/logistics" },
      { "title": "Customs", "desc": "Compliance, documentation, and customs clearance", "icon": "📋", "link": "/services/customs" }
    ],
    "mapSection": {
      "title": "Strategic Warehouse Locations",
      "subtitle": "Fulfillment centers strategically positioned across North America for fast, reliable delivery"
    },
    "benefitsSection": {
      "title": "Why ShipFex?",
      "subtitle": "Built on trust, transparency, and operational excellence"
    },
    "benefits": [
      { "icon": "trending_up", "title": "Fast Turnaround", "desc": "Same-day processing for most orders" },
      { "icon": "users", "title": "Dedicated Support", "desc": "24/7 customer service and account managers" },
      { "icon": "globe", "title": "North America Coverage", "desc": "Strategic warehouse locations across the US and Canada" },
      { "icon": "shield", "title": "Trust & Transparency", "desc": "Real-time tracking and honest pricing" }
    ],
    "cta": {
      "title": "Ready to Scale Your Business?",
      "subtitle": "Join hundreds of e-commerce businesses that trust ShipFex for their fulfillment needs",
      "primaryCta": { "label": "Get Started Free", "href": "/signup" },
      "secondaryCta": { "label": "Contact Sales", "href": "/contact" }
    }
  }
  $$::jsonb
WHERE NOT EXISTS (
  SELECT 1 FROM public_home_content WHERE tenant_id = '00000000-0000-0000-0000-000000000001'
);
