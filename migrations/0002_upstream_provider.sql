-- Add provider type for multi-provider upstream routing.
ALTER TABLE upstreams ADD COLUMN provider TEXT NOT NULL DEFAULT 'gemini';

