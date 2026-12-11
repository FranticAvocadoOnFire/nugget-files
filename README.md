# Nugget Files

GreenNugget's file manager — Rust/GTK4/libadwaita (blueprint §8),
UI inspired by the **Nemo** file manager (Cinnamon): breadcrumb path
bar with back/forward/up, Places + Devices sidebar, grid/list views
with zoom, sort controls, hidden-files toggle, current-folder search,
status bar with item count/selection/free space, and a right-click
context menu.

## Features (v0.1)

- Grid view with zoomable icons + async freedesktop thumbnails
  (images via gdk-pixbuf, video via `ffmpegthumbnailer` when present),
  list view (Name / Size / Type / Modified), dirs-first sorting
  (Name/Size/Date, asc/desc), hidden-files toggle, in-folder search.
- Sidebar: Home/Desktop/Documents/Downloads/Pictures/Music/Videos,
  Trash, Computer + live mounts (VolumeMonitor signals refresh it).
- Navigation: breadcrumbs, back/forward history, Up, sidebar jumps.
- Selection: multi-select (Ctrl+click), Ctrl+A, keyboard:
  Delete (trash), Shift+Delete (permanent, confirmed), F2 rename,
  Ctrl+C/X/V copy/cut/paste, Ctrl+L focus search.
- Context menu: Open, Open With… (app chooser), Cut/Copy/Paste,
  Rename, Move to Trash / Restore (in Trash), Delete Permanently,
  Properties (computed folder size/count), Open Terminal Here.
- Trash view (`trash://` via GIO): restore, permanent delete,
  Empty Trash. Status bar shows free space of the current filesystem.

## Run it (dev host)

```bash
cargo run            # or cargo build --release
```

Needs `gtk4`, `libadwaita`, `ffmpegthumbnailer` (optional, for video
thumbnails). Shipped in the GreenNugget ISO profile (`/usr/bin/nugget-files`
+ gem-folder icon + desktop entry, installer copies to targets,
`SUPER+E` opens it, default `inode/directory` handler); `./install.sh`
does a user-local install on a dev host.

## Deliberately out of v1 (blueprint §8.2)

Tabs, split view, recursive search/indexing (current-folder filter
only), archive extraction UI (system `file-roller` opens archives),
desktop-icons extension, network browsing beyond already-mounted
shares, bookmark editing UI. GtkDialog usage is deprecated since
GTK 4.10 — migrate simple dialogs to GtkAlertDialog/Popover forms
when time allows.
