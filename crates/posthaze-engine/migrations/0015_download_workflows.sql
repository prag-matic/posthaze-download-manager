ALTER TABLE settings ADD COLUMN default_workflow TEXT NOT NULL DEFAULT 'preflight';
ALTER TABLE settings ADD COLUMN browser_capture_workflow TEXT;
ALTER TABLE settings ADD COLUMN manual_add_workflow TEXT;
