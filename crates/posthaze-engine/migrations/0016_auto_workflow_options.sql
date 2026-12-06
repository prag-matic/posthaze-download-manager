ALTER TABLE settings ADD COLUMN auto_workflow_start_paused INTEGER NOT NULL DEFAULT 0;
ALTER TABLE settings ADD COLUMN auto_workflow_focus_main_window INTEGER NOT NULL DEFAULT 0;
ALTER TABLE settings ADD COLUMN auto_workflow_select_row INTEGER NOT NULL DEFAULT 1;
ALTER TABLE settings ADD COLUMN auto_workflow_open_inspector INTEGER NOT NULL DEFAULT 0;
