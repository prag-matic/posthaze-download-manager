-- Ticket 05: Default completion option for DownloadProgressWindow.
ALTER TABLE settings ADD COLUMN progress_window_close_on_complete INTEGER NOT NULL DEFAULT 0;
