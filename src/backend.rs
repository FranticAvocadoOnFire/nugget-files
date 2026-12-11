//! Filesystem backend for Nugget Files: GIO-based listing (local +
//! trash://), mounts, file operations and freedesktop thumbnails.
//! All functions are synchronous and meant to be called from blocking
//! threads (see ui.rs `blocking`), never on the GTK main thread for
//! anything touching the disk.

use gtk4::gio;
use gtk4::prelude::*;
use std::path::{Path, PathBuf};

pub const TRASH_URI: &str = "trash://";

#[derive(Clone, Copy, PartialEq)]
pub enum SortKind {
    Name,
    Size,
    Date,
}

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    /// file:// URI (trash items: their trash:// URI)
    pub uri: String,
    /// Native path; None for trash items.
    pub local_path: Option<PathBuf>,
    pub is_dir: bool,
    pub size: u64,
    /// Modification time (unix seconds)
    pub modified: Option<i64>,
    pub mime: String,
    /// Icon theme name, or absolute icon file path (file icons).
    /// Stored as String (not gio::Icon) so Entry stays Send for
    /// blocking-thread thumbnail generation.
    pub icon: Option<String>,
    pub hidden: bool,
    /// Original path for trash items (metadata::trash::orig-path)
    pub orig_path: Option<String>,
}

fn icon_string(info: &gio::FileInfo) -> Option<String> {
    let icon = info.icon()?;
    if let Ok(themed) = icon.clone().downcast::<gio::ThemedIcon>() {
        if let Some(first) = themed.names().first() {
            return Some(first.to_string());
        }
    }
    if let Ok(file_icon) = icon.clone().downcast::<gio::FileIcon>() {
        if let Some(p) = file_icon.file().path() {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    None
}

fn entry_from_info(
    file: &gio::File,
    info: &gio::FileInfo,
    orig_path: Option<String>,
) -> Entry {
    let name = info.name().to_string_lossy().into_owned();
    Entry {
        hidden: name.starts_with('.'),
        uri: file.uri().to_string(),
        local_path: if file.uri().starts_with("file://") {
            file.path()
        } else {
            None
        },
        name,
        is_dir: info.file_type() == gio::FileType::Directory,
        size: u64::try_from(info.size()).unwrap_or(0),
        modified: info.modification_date_time().map(|d| d.to_unix()),
        mime: info.content_type().map(|s| s.to_string()).unwrap_or_default(),
        icon: icon_string(info),
        orig_path,
    }
}

fn enumerate(file: &gio::File) -> Result<Vec<Entry>, String> {
    let en = file
        .enumerate_children(
            "standard::*,metadata::trash::orig-path",
            gio::FileQueryInfoFlags::NONE,
            None::<&gio::Cancellable>,
        )
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    loop {
        let info = en
            .next_file(None::<&gio::Cancellable>)
            .map_err(|e| e.to_string())?;
        let Some(info) = info else { break };
        let child = en.child(&info);
        let orig = info
            .attribute_string("metadata::trash::orig-path")
            .map(|g| g.to_string());
        out.push(entry_from_info(&child, &info, orig));
    }
    Ok(out)
}

/// Sort: directories first (always), then by kind/direction within groups.
pub fn sort_entries(entries: &mut Vec<Entry>, kind: SortKind, ascending: bool) {
    entries.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| {
            let ord = match kind {
                SortKind::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortKind::Size => a.size.cmp(&b.size),
                SortKind::Date => a.modified.unwrap_or(0).cmp(&b.modified.unwrap_or(0)),
            };
            if ascending {
                ord
            } else {
                ord.reverse()
            }
        })
    });
}

pub fn list_local(dir: &Path, sort: SortKind, ascending: bool) -> Result<Vec<Entry>, String> {
    let mut entries = enumerate(&gio::File::for_path(dir))?;
    sort_entries(&mut entries, sort, ascending);
    Ok(entries)
}

pub fn list_trash(sort: SortKind, ascending: bool) -> Result<Vec<Entry>, String> {
    let mut entries = enumerate(&gio::File::for_uri(TRASH_URI))?;
    sort_entries(&mut entries, sort, ascending);
    Ok(entries)
}

/// (label, root path) for mounted volumes, for the sidebar Devices section.
pub fn list_mounts() -> Vec<(String, PathBuf)> {
    let mon = gio::VolumeMonitor::get();
    mon.mounts()
        .iter()
        .filter_map(|m| {
            let root = m.root();
            let path = root.path()?;
            Some((m.name().to_string(), path))
        })
        .collect()
}

/// (free, total) bytes for the filesystem containing `dir`.
pub fn free_space(dir: &Path) -> Option<(u64, u64)> {
    let info = gio::File::for_path(dir).query_filesystem_info(
        "filesystem::free,filesystem::size",
        None::<&gio::Cancellable>,
    ).ok()?;
    Some((
        info.attribute_uint64(gio::FILE_ATTRIBUTE_FILESYSTEM_FREE),
        info.attribute_uint64(gio::FILE_ATTRIBUTE_FILESYSTEM_SIZE),
    ))
}

// ---------------------------------------------------------------------------
// Operations (blocking-thread safe)
// ---------------------------------------------------------------------------

pub fn trash_uris(uris: &[String]) -> Result<(), String> {
    for u in uris {
        gio::File::for_uri(u)
            .trash(None::<&gio::Cancellable>)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn delete_permanent(uris: &[String]) -> Result<(), String> {
    for u in uris {
        gio::File::for_uri(u)
            .delete(None::<&gio::Cancellable>)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn restore_trash(uris: &[String]) -> Result<(), String> {
    for u in uris {
        let file = gio::File::for_uri(u);
        let info = file
            .query_info("metadata::trash::orig-path", gio::FileQueryInfoFlags::NONE, None::<&gio::Cancellable>)
            .map_err(|e| e.to_string())?;
        let orig = info
            .attribute_string("metadata::trash::orig-path")
            .ok_or("trash item has no original path")?;
        let dest_dir = Path::new(&orig)
            .parent()
            .ok_or("bad original path")?
            .to_path_buf();
        std::fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
        file.move_(
            &gio::File::for_path(&orig),
            gio::FileCopyFlags::NONE,
            None::<&gio::Cancellable>,
            None,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn empty_trash() -> Result<(), String> {
    let uris: Vec<String> = list_trash(SortKind::Name, true)?
        .iter()
        .map(|e| e.uri.clone())
        .collect();
    delete_permanent(&uris)
}

fn unique_dest(dir: &Path, name: &str) -> PathBuf {
    let mut candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    for n in 1.. {
        candidate = dir.join(format!("{stem} (copy {n}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    candidate
}

fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if src.is_dir() {
        std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(src).map_err(|e| e.to_string())? {
            let e = e.map_err(|e| e.to_string())?;
            copy_recursive(&e.path(), &dst.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dst).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Copy (cut=false) or move (cut=true) local paths into dest_dir,
/// uniquifying conflicting names ("name (copy 1)").
pub fn paste_paths(sources: &[PathBuf], dest_dir: &Path, cut: bool) -> Result<(), String> {
    for src in sources {
        let name = src
            .file_name()
            .ok_or("source has no file name")?
            .to_string_lossy()
            .into_owned();
        let dst = unique_dest(dest_dir, &name);
        if cut {
            match std::fs::rename(src, &dst) {
                Ok(()) => {}
                Err(_) => {
                    copy_recursive(src, &dst)?;
                    if src.is_dir() {
                        std::fs::remove_dir_all(src).map_err(|e| e.to_string())?;
                    } else {
                        std::fs::remove_file(src).map_err(|e| e.to_string())?;
                    }
                }
            }
        } else {
            copy_recursive(src, &dst)?;
        }
    }
    Ok(())
}

pub fn rename_local(path: &Path, new_name: &str) -> Result<(), String> {
    let new_name = new_name.trim();
    if new_name.is_empty() || new_name.contains('/') {
        return Err("invalid name".into());
    }
    let dest = path.with_file_name(new_name);
    if dest.exists() {
        return Err(format!("{} already exists", dest.display()));
    }
    std::fs::rename(path, &dest).map_err(|e| e.to_string())
}

pub fn create_folder(dir: &Path, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') {
        return Err("invalid name".into());
    }
    let dest = dir.join(name);
    if dest.exists() {
        return Err(format!("{} already exists", dest.display()));
    }
    std::fs::create_dir(&dest).map_err(|e| e.to_string())
}

/// Launch the default app for a file (gio default by MIME type).
pub fn launch_default(uri: &str, mime: &str) -> Result<(), String> {
    let file = gio::File::for_uri(uri);
    let app = gio::AppInfo::default_for_type(mime, false)
        .or_else(|| gio::AppInfo::default_for_uri_scheme("file"))
        .ok_or_else(|| format!("no app registered for {mime}"))?;
    app.launch(&[file], None::<&gio::AppLaunchContext>)
        .map_err(|e| e.to_string())
}

/// Apps that claim to support a MIME type, for "Open With…".
pub fn apps_for_mime(mime: &str) -> Vec<gio::AppInfo> {
    gio::AppInfo::all()
        .into_iter()
        .filter(|a| a.supports_files() && (a.supported_types().iter().any(|t| t == mime)))
        .collect()
}

pub fn launch_with_app(app: &gio::AppInfo, uri: &str) -> Result<(), String> {
    app.launch(
        &[gio::File::for_uri(uri)],
        None::<&gio::AppLaunchContext>,
    )
    .map_err(|e| e.to_string())
}

/// Is a terminal entry to open `dir` in (GreenNugget ships nuggetty; foot fallback).
pub fn open_terminal_here(dir: &Path) {
    for term in ["nuggetty", "foot", "xterm"] {
        if std::process::Command::new(term)
            .current_dir(dir)
            .stdin(std::process::Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
}

// ---------------------------------------------------------------------------
// Thumbnails (freedesktop cache spec: ~/.cache/thumbnails/normal/<md5>.png)
// ---------------------------------------------------------------------------

pub fn thumbnail_path_for_uri(uri: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let digest = md5::compute(uri.as_bytes());
    PathBuf::from(home)
        .join(".cache/thumbnails/normal")
        .join(format!("{digest:x}.png"))
}

/// Generate (or fetch) a thumbnail for an image/video entry.
/// Returns Some(path) only when a usable thumbnail file exists afterwards.
pub fn generate_thumbnail(entry: &Entry) -> Option<PathBuf> {
    let local = entry.local_path.as_ref()?;
    let cache = thumbnail_path_for_uri(&entry.uri);
    if cache.exists() {
        return Some(cache);
    }
    std::fs::create_dir_all(cache.parent()?).ok()?;
    if entry.mime.starts_with("image/") {
        let pix = gtk4::gdk_pixbuf::Pixbuf::from_file_at_size(local, 256, 256).ok()?;
        pix.savev(&cache, "png", &[]).ok()?;
    } else if entry.mime.starts_with("video/") {
        let st = std::process::Command::new("ffmpegthumbnailer")
            .args(["-i"])
            .arg(local)
            .args(["-o"])
            .arg(&cache)
            .args(["-s", "256"])
            .stdin(std::process::Stdio::null())
            .status()
            .ok()?;
        if !st.success() {
            return None;
        }
    } else {
        return None;
    }
    cache.exists().then_some(cache)
}

// ---------------------------------------------------------------------------
// Formatting helpers
// ---------------------------------------------------------------------------

pub fn fmt_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} B", bytes)
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

pub fn fmt_modified(unix: Option<i64>) -> String {
    match unix {
        Some(t) => gtk4::glib::DateTime::from_unix_local(t)
            .ok()
            .and_then(|d| d.format("%Y-%m-%d %H:%M").ok())
            .map(|s| s.to_string())
            .unwrap_or_default(),
        None => "—".into(),
    }
}

pub fn kind_label(mime: &str, is_dir: bool) -> String {
    if is_dir {
        "Folder".into()
    } else if mime.is_empty() {
        "File".into()
    } else {
        mime.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool, size: u64) -> Entry {
        Entry {
            name: name.into(),
            uri: format!("file:///x/{name}"),
            local_path: Some(PathBuf::from(format!("/x/{name}"))),
            is_dir,
            size,
            modified: None,
            mime: if is_dir { "inode/directory".into() } else { "text/plain".into() },
            icon: None,
            hidden: name.starts_with('.'),
            orig_path: None,
        }
    }

    #[test]
    fn sorts_dirs_first_then_name() {
        let mut v = vec![entry("b.txt", false, 2), entry("adir", true, 0), entry("a.txt", false, 1)];
        sort_entries(&mut v, SortKind::Name, true);
        assert_eq!(v[0].name, "adir");
        assert_eq!(v[1].name, "a.txt");
        sort_entries(&mut v, SortKind::Size, false);
        assert_eq!(v[1].name, "b.txt"); // larger first, still after dirs
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(fmt_size(512), "512 B");
        assert_eq!(fmt_size(1536), "1.5 KiB");
        assert_eq!(fmt_size(5 * 1024 * 1024), "5.0 MiB");
    }

    #[test]
    fn uniquifies_names() {
        let dir = std::env::temp_dir().join("nugget-files-test-uniq");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        assert_eq!(unique_dest(&dir, "a.txt").file_name().unwrap(), "a (copy 1).txt");
        assert_eq!(unique_dest(&dir, "new.txt").file_name().unwrap(), "new.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
