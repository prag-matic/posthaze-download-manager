//! Main-window Command Palette (`Ctrl+K`) overlay rendering.

use chronophoto_ui::components::menus::{CommandItem, CommandPalette, CommandState};
use gpui_kit::*;

use crate::view_model::{
    CommandPaletteAction, DownloadRowView, build_command_palette_entries,
    resolve_command_palette_entry,
};

/// Renders the main-window command palette overlay (`Ctrl+K`).
pub(crate) fn render_command_palette<FClose, FConfirm>(
    command_state: &Entity<CommandState>,
    open: bool,
    rows: &[DownloadRowView],
    active_theme: &str,
    on_close: FClose,
    on_confirm: FConfirm,
) -> impl IntoElement
where
    FClose: Fn(&mut Window, &mut App) + 'static,
    FConfirm: Fn(CommandPaletteAction, &mut Window, &mut App) + 'static,
{
    let entries = build_command_palette_entries(rows, active_theme);
    let mut palette = CommandPalette::modal("main-command-palette", command_state, open)
        .placeholder("Type a command, download, or theme...");

    for entry in &entries {
        palette = palette.item(
            CommandItem::new()
                .label(entry.label.clone())
                .keywords(entry.keywords.clone())
                .checked(entry.checked),
        );
    }

    palette
        .on_close(move |window, cx| {
            on_close(window, cx);
        })
        .on_confirm(move |idx, window, cx| {
            if let Some(action) = resolve_command_palette_entry(&entries, idx.row).cloned() {
                on_confirm(action, window, cx);
            }
        })
}
