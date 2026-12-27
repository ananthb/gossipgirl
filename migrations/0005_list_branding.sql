-- Per-list email branding (brandName, logoUrl, accentColor, siteUrl, footerText).
ALTER TABLE outputs ADD COLUMN branding_json TEXT NOT NULL DEFAULT '{}';

UPDATE outputs
SET branding_json = json_object('brandName', from_name)
WHERE trim(from_name) != '' AND branding_json = '{}';
