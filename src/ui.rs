//! Nugget Files UI. See backend.rs for filesystem operations.

use crate::backend::{self, Entry, SortKind};
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

struct Ui {
    window: adw::ApplicationWindow,
    stack: gtk4::Stack,
    grid: gtk4::FlowBox,
    list: gtk4::ListBox,
    places_list: gtk4::ListBox,
    devices_list: gtk4::ListBox,
    place_paths: RefCell<Vec<String>>,
    device_paths: RefCell<Vec<String>>,
    path_box: gtk4::Box,
    back_btn: gtk4::Button,
    fwd_btn: gtk4::Button,
    up_btn: gtk4::Button,
    search: gtk4::SearchEntry,
    status_label: gtk4::Label,
    free_label: gtk4::Label,
    empty_trash_btn: gtk4::Button,
    current: RefCell<String>,
    back_stack: RefCell<Vec<String>>,
    fwd_stack: RefCell<Vec<String>>,
    all_entries: RefCell<Vec<Entry>>,
    visible_entries: RefCell<Vec<Entry>>,
    selected_uris: RefCell<HashSet<String>>,
    show_hidden: RefCell<bool>,
    sort_kind: RefCell<SortKind>,
    ascending: RefCell<bool>,
    sort_btn: gtk4::Button,
    zoom_index: RefCell<usize>,
    clipboard: RefCell<Option<(Vec<PathBuf>, bool)>>,
    // Kept alive for its mount signals; obtain() is a global singleton.
    #[allow(dead_code)]
    monitor: gio::VolumeMonitor,
}

const ZOOMS: [i32; 4] = [48, 64, 96, 128];

pub fn run() {
    let app = adw::Application::new(
        Some("org.greennugget.Files"),
        gtk4::gio::ApplicationFlags::empty(),
    );
    app.connect_activate(|app| build(app));
    app.run();
}

fn home_dir() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("/"))
}

fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(work());
    });
    glib::MainContext::default().spawn_local(async move {
        if let Ok(v) = rx.recv().await {
            done(v);
        }
    });
}

fn special_dir(kind: glib::UserDirectory, fallback: &str) -> PathBuf {
    glib::user_special_dir(kind).unwrap_or_else(|| home_dir().join(fallback))
}

fn build(app: &adw::Application) {
    let window = adw::ApplicationWindow::new(app);
    window.set_title(Some("Nugget Files"));
    window.set_icon_name(Some("org.greennugget.Files"));
    window.set_default_size(1180, 760);

    // --- Header: nav buttons + breadcrumbs -------------------------------
    let back_btn = gtk4::Button::builder().icon_name("go-previous-symbolic").tooltip_text("Back").build();
    let fwd_btn = gtk4::Button::builder().icon_name("go-next-symbolic").tooltip_text("Forward").build();
    let up_btn = gtk4::Button::builder().icon_name("go-up-symbolic").tooltip_text("Up one level").build();
    let path_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 2);
    path_box.set_hexpand(true);
    let header = adw::HeaderBar::new();
    header.pack_start(&back_btn);
    header.pack_start(&fwd_btn);
    header.pack_start(&up_btn);
    header.set_title_widget(Some(&path_box));

    // --- Sidebar: Places + Devices ---------------------------------------
    let places_list = gtk4::ListBox::new();
    places_list.set_selection_mode(gtk4::SelectionMode::Single);
    let places: Vec<(&str, &str, PathBuf)> = vec![
        ("user-home-symbolic", "Home", home_dir()),
        ("user-desktop-symbolic", "Desktop", special_dir(glib::UserDirectory::Desktop, "Desktop")),
        ("folder-documents-symbolic", "Documents", special_dir(glib::UserDirectory::Documents, "Documents")),
        ("folder-download-symbolic", "Downloads", special_dir(glib::UserDirectory::Downloads, "Downloads")),
        ("folder-pictures-symbolic", "Pictures", special_dir(glib::UserDirectory::Pictures, "Pictures")),
        ("folder-music-symbolic", "Music", special_dir(glib::UserDirectory::Music, "Music")),
        ("folder-videos-symbolic", "Videos", special_dir(glib::UserDirectory::Videos, "Videos")),
        ("user-trash-symbolic", "Trash", PathBuf::from(backend::TRASH_URI)),
    ];
    let mut place_paths: Vec<String> = Vec::new();
    for (icon, label, p) in &places {
        if p.to_string_lossy() == backend::TRASH_URI || p.exists() {
            places_list.append(&sidebar_row(icon, label));
            place_paths.push(p.to_string_lossy().into_owned());
        }
    }
    let devices_header = section_label("Devices");
    let devices_list = gtk4::ListBox::new();
    devices_list.set_selection_mode(gtk4::SelectionMode::Single);
    let sidebar_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    sidebar_box.set_margin_top(8);
    sidebar_box.append(&section_label("Places"));
    sidebar_box.append(&places_list);
    sidebar_box.append(&devices_header);
    sidebar_box.append(&devices_list);
    sidebar_box.set_size_request(210, -1);
    let sidebar_scroll = gtk4::ScrolledWindow::builder().child(&sidebar_box).vexpand(true).build();

    // --- Toolbar ------------------------------------------------------------
    let new_folder_btn = gtk4::Button::builder()
        .icon_name("folder-new-symbolic")
        .tooltip_text("New Folder")
        .build();
    let trash_btn = gtk4::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text("Move selection to Trash (Delete)")
        .build();
    let empty_trash_btn = gtk4::Button::with_label("Empty Trash");
    empty_trash_btn.add_css_class("destructive-action");
    empty_trash_btn.set_visible(false);
    let sort_btn = gtk4::Button::with_label("Sort: Name ↑");
    let order_btn = gtk4::Button::with_label("↑");
    order_btn.set_tooltip_text(Some("Toggle ascending/descending"));
    let hidden_btn = gtk4::ToggleButton::with_label("Hidden");
    hidden_btn.set_tooltip_text(Some("Show hidden files"));
    let grid_btn = gtk4::ToggleButton::builder().label("Grid").build();
    let list_btn = gtk4::ToggleButton::builder().label("List").build();
    list_btn.set_group(Some(&grid_btn));
    grid_btn.set_active(true);
    let zoom = gtk4::Scale::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .digits(0)
        .width_request(110)
        .build();
    zoom.set_value(1.0);
    zoom.set_range(0.0, 3.0);
    zoom.set_increments(1.0, 1.0);
    let search = gtk4::SearchEntry::builder()
        .placeholder_text("Search here…")
        .width_request(200)
        .build();

    let toolbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    toolbar.set_margin_start(12);
    toolbar.set_margin_end(12);
    toolbar.set_margin_top(8);
    toolbar.set_margin_bottom(4);
    toolbar.append(&new_folder_btn);
    toolbar.append(&trash_btn);
    toolbar.append(&empty_trash_btn);
    let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    toolbar.append(&spacer);
    toolbar.append(&sort_btn);
    toolbar.append(&order_btn);
    toolbar.append(&hidden_btn);
    toolbar.append(&grid_btn);
    toolbar.append(&list_btn);
    toolbar.append(&zoom);
    toolbar.append(&search);

    // --- Main views -----------------------------------------------------------
    let grid = gtk4::FlowBox::new();
    grid.set_selection_mode(gtk4::SelectionMode::Multiple);
    grid.set_activate_on_single_click(false);
    grid.set_min_children_per_line(1);
    grid.set_max_children_per_line(24);
    grid.set_column_spacing(6);
    grid.set_row_spacing(6);
    grid.set_margin_start(10);
    grid.set_margin_end(10);
    grid.set_margin_top(10);
    grid.set_margin_bottom(10);
    let grid_scroll = gtk4::ScrolledWindow::builder().child(&grid).hexpand(true).vexpand(true).build();

    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::Multiple);
    list.set_margin_start(10);
    list.set_margin_end(10);
    list.set_margin_top(10);
    list.set_margin_bottom(10);
    let list_scroll = gtk4::ScrolledWindow::builder().child(&list).hexpand(true).vexpand(true).build();

    let stack = gtk4::Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);
    stack.add_titled(&grid_scroll, Some("grid"), "Grid");
    stack.add_titled(&list_scroll, Some("list"), "List");

    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.set_hexpand(true);
    content.append(&toolbar);
    content.append(&stack);

    // --- Status bar -------------------------------------------------------------
    let status_label = gtk4::Label::new(None);
    status_label.set_xalign(0.0);
    status_label.set_margin_start(12);
    let free_label = gtk4::Label::new(None);
    free_label.add_css_class("dim-label");
    free_label.set_margin_end(12);
    let free_spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    free_spacer.set_hexpand(true);
    let status_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    status_bar.set_margin_top(6);
    status_bar.set_margin_bottom(6);
    status_bar.append(&status_label);
    status_bar.append(&free_spacer);
    status_bar.append(&free_label);

    let sep = gtk4::Separator::new(gtk4::Orientation::Vertical);
    let paned = gtk4::Paned::new(gtk4::Orientation::Horizontal);
    paned.set_position(230);
    paned.set_wide_handle(true);
    paned.set_hexpand(true);
    paned.set_vexpand(true);
    paned.set_start_child(Some(&sidebar_scroll));
    paned.set_end_child(Some(&content));

    let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    root.set_size_request(680, 500);
    root.append(&header);
    root.append(&paned);
    root.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    root.append(&status_bar);
    window.set_content(Some(&root));
    let _ = sep;

    let monitor = gio::VolumeMonitor::get();
    let ui = Rc::new(Ui {
        window: window.clone(),
        stack: stack.clone(),
        grid: grid.clone(),
        list: list.clone(),
        places_list: places_list.clone(),
        devices_list: devices_list.clone(),
        place_paths: RefCell::new(place_paths),
        device_paths: RefCell::new(Vec::new()),
        path_box,
        back_btn: back_btn.clone(),
        fwd_btn: fwd_btn.clone(),
        up_btn: up_btn.clone(),
        search: search.clone(),
        status_label,
        free_label,
        empty_trash_btn: empty_trash_btn.clone(),
        current: RefCell::new(home_dir().to_string_lossy().into_owned()),
        back_stack: RefCell::new(Vec::new()),
        fwd_stack: RefCell::new(Vec::new()),
        all_entries: RefCell::new(Vec::new()),
        visible_entries: RefCell::new(Vec::new()),
        selected_uris: RefCell::new(HashSet::new()),
        show_hidden: RefCell::new(false),
        sort_kind: RefCell::new(SortKind::Name),
        ascending: RefCell::new(true),
        sort_btn: sort_btn.clone(),
        zoom_index: RefCell::new(1),
        clipboard: RefCell::new(None),
        monitor: monitor.clone(),
    });

    // --- Signals -----------------------------------------------------------------
    {
        let ui_c = ui.clone();
        back_btn.connect_clicked(move |_| {
            if let Some(prev) = ui_c.back_stack.borrow_mut().pop() {
                let cur = ui_c.current.borrow().clone();
                ui_c.fwd_stack.borrow_mut().push(cur);
                navigate(&ui_c, prev, false);
            }
        });
    }
    {
        let ui_c = ui.clone();
        fwd_btn.connect_clicked(move |_| {
            if let Some(next) = ui_c.fwd_stack.borrow_mut().pop() {
                let cur = ui_c.current.borrow().clone();
                ui_c.back_stack.borrow_mut().push(cur);
                navigate(&ui_c, next, false);
            }
        });
    }
    {
        let ui_c = ui.clone();
        up_btn.connect_clicked(move |_| {
            let cur = ui_c.current.borrow().clone();
            if cur != backend::TRASH_URI {
                if let Some(parent) = Path::new(&cur).parent() {
                    navigate(&ui_c, parent.to_string_lossy().into_owned(), true);
                }
            }
        });
    }
    {
        let ui_c = ui.clone();
        places_list.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                let paths = ui_c.place_paths.borrow();
                if let Some(p) = paths.get(row.index() as usize) {
                    let dest = p.clone();
                    drop(paths);
                    if dest == *ui_c.current.borrow() {
                        return; // already here (also breaks select_row recursion)
                    }
                    ui_c.devices_list.unselect_all();
                    navigate(&ui_c, dest, true);
                }
            }
        });
    }
    {
        let ui_c = ui.clone();
        devices_list.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                let paths = ui_c.device_paths.borrow();
                if let Some(p) = paths.get(row.index() as usize) {
                    let dest = p.clone();
                    drop(paths);
                    if dest == *ui_c.current.borrow() {
                        return; // already here (also breaks select_row recursion)
                    }
                    ui_c.places_list.unselect_all();
                    navigate(&ui_c, dest, true);
                }
            }
        });
    }
    {
        let ui_c = ui.clone();
        grid_btn.connect_toggled(move |b| {
            if b.is_active() {
                ui_c.stack.set_visible_child_name("grid");
            }
        });
    }
    {
        let ui_c = ui.clone();
        list_btn.connect_toggled(move |b| {
            if b.is_active() {
                ui_c.stack.set_visible_child_name("list");
            }
        });
    }
    {
        let ui_c = ui.clone();
        zoom.connect_value_changed(move |z| {
            let idx = z.value().round().clamp(0.0, 3.0) as usize;
            *ui_c.zoom_index.borrow_mut() = idx;
            render(&ui_c);
        });
    }
    {
        let ui_c = ui.clone();
        search.connect_search_changed(move |_| render(&ui_c));
    }
    {
        let ui_c = ui.clone();
        hidden_btn.connect_toggled(move |b| {
            *ui_c.show_hidden.borrow_mut() = b.is_active();
            render(&ui_c);
        });
    }
    {
        let ui_c = ui.clone();
        sort_btn.connect_clicked(move |btn| {
            let next = match *ui_c.sort_kind.borrow() {
                SortKind::Name => SortKind::Size,
                SortKind::Size => SortKind::Date,
                SortKind::Date => SortKind::Name,
            };
            *ui_c.sort_kind.borrow_mut() = next;
            update_sort_label(&ui_c);
            let _ = btn;
            reload(&ui_c);
        });
    }
    {
        let ui_c = ui.clone();
        order_btn.connect_clicked(move |_| {
            let a = !*ui_c.ascending.borrow();
            *ui_c.ascending.borrow_mut() = a;
            update_sort_label(&ui_c);
            reload(&ui_c);
        });
    }
    {
        let ui_c = ui.clone();
        new_folder_btn.connect_clicked(move |_| {
            if *ui_c.current.borrow() == backend::TRASH_URI {
                return;
            }
            let ui2 = ui_c.clone();
            text_dialog(
                &ui_c,
                "New Folder",
                "Folder name:",
                "Untitled Folder",
                "Create",
                move |name| {
                    let cur = ui2.current.borrow().clone();
                    let ui3 = ui2.clone();
                    blocking(
                        move || backend::create_folder(Path::new(&cur), &name),
                        move |res| match res {
                            Ok(()) => reload(&ui3),
                            Err(e) => error_dialog(&ui3, &e),
                        },
                    );
                },
            );
        });
    }
    {
        let ui_c = ui.clone();
        trash_btn.connect_clicked(move |_| trash_selected(&ui_c));
    }
    {
        let ui_c = ui.clone();
        empty_trash_btn.connect_clicked(move |_| {
            let ui2 = ui_c.clone();
            confirm(
                &ui_c,
                "Empty Trash?",
                "All items in the Trash will be permanently deleted.",
                "Empty Trash",
                move || {
                    blocking(
                        backend::empty_trash,
                        move |res| match res {
                            Ok(()) => reload(&ui2),
                            Err(e) => error_dialog(&ui2, &e),
                        },
                    );
                },
            );
        });
    }
    {
        let ui_c = ui.clone();
        grid.connect_child_activated(move |_, child| {
            let idx = child.index() as usize;
            if let Some(e) = ui_c.visible_entries.borrow().get(idx).cloned() {
                activate_entry(&ui_c, &e);
            }
        });
    }
    {
        let ui_c = ui.clone();
        list.connect_row_activated(move |_, row| {
            let idx = row.index() as usize;
            if let Some(e) = ui_c.visible_entries.borrow().get(idx).cloned() {
                activate_entry(&ui_c, &e);
            }
        });
    }
    {
        let ui_c = ui.clone();
        monitor.connect_mount_added(move |_, _| refresh_devices(&ui_c));
    }
    {
        let ui_c = ui.clone();
        monitor.connect_mount_removed(move |_, _| refresh_devices(&ui_c));
    }
    {
        let ui_c = ui.clone();
        let key_controller = gtk4::EventControllerKey::new();
        key_controller.connect_key_pressed(move |_, key, _, state| {
            handle_key(&ui_c, key, state).into()
        });
        window.add_controller(key_controller);
    }

    window.present();
    refresh_devices(&ui);
    // NOTE: bind the clone first — passing &ui.current.borrow().clone()
    // keeps the Ref guard alive for the whole call, and the sidebar
    // handler's navigate() then panics on borrow_mut().
    let initial = ui.current.borrow().clone();
    select_sidebar_for(&ui, &initial);
    build_breadcrumbs(&ui);
    update_nav_buttons(&ui);
    reload(&ui);
}

fn section_label(text: &str) -> gtk4::Label {
    let l = gtk4::Label::new(Some(text));
    l.add_css_class("dim-label");
    l.add_css_class("caption-heading");
    l.set_xalign(0.0);
    l.set_margin_start(12);
    l.set_margin_top(8);
    l.set_margin_bottom(2);
    l
}

fn sidebar_row(icon: &str, label: &str) -> gtk4::ListBoxRow {
    let img = gtk4::Image::builder().icon_name(icon).pixel_size(18).build();
    let lab = gtk4::Label::new(Some(label));
    lab.set_hexpand(true);
    lab.set_xalign(0.0);
    let bx = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    bx.set_margin_start(12);
    bx.set_margin_end(12);
    bx.set_margin_top(7);
    bx.set_margin_bottom(7);
    bx.append(&img);
    bx.append(&lab);
    let row = gtk4::ListBoxRow::new();
    row.set_child(Some(&bx));
    row
}

fn update_sort_label(ui: &Ui) {
    let kind = match *ui.sort_kind.borrow() {
        SortKind::Name => "Name",
        SortKind::Size => "Size",
        SortKind::Date => "Date",
    };
    let arrow = if *ui.ascending.borrow() { "↑" } else { "↓" };
    ui.sort_btn.set_label(&format!("Sort: {kind} {arrow}"));
}

fn refresh_devices(ui: &Rc<Ui>) {
    while let Some(child) = ui.devices_list.first_child() {
        ui.devices_list.remove(&child);
    }
    let mut paths: Vec<String> = Vec::new();
    ui.devices_list.append(&sidebar_row("computer-symbolic", "Computer"));
    paths.push("/".into());
    for (label, path) in backend::list_mounts() {
        let s = path.to_string_lossy().into_owned();
        if paths.contains(&s) {
            continue;
        }
        ui.devices_list.append(&sidebar_row("folder-symbolic", &label));
        paths.push(s);
    }
    *ui.device_paths.borrow_mut() = paths;
}

fn select_sidebar_for(ui: &Rc<Ui>, dest: &str) {
    if let Some(i) = ui.place_paths.borrow().iter().position(|p| p == dest) {
        ui.devices_list.unselect_all();
        if let Some(row) = ui.places_list.row_at_index(i as i32) {
            ui.places_list.select_row(Some(&row));
        }
        return;
    }
    if let Some(i) = ui.device_paths.borrow().iter().position(|p| p == dest) {
        ui.places_list.unselect_all();
        if let Some(row) = ui.devices_list.row_at_index(i as i32) {
            ui.devices_list.select_row(Some(&row));
        }
    }
}

fn navigate(ui: &Rc<Ui>, dest: String, record: bool) {
    if record && *ui.current.borrow() != dest {
        let cur = ui.current.borrow().clone();
        ui.back_stack.borrow_mut().push(cur);
        ui.fwd_stack.borrow_mut().clear();
    }
    *ui.current.borrow_mut() = dest.clone();
    ui.selected_uris.borrow_mut().clear();
    ui.search.set_text("");
    build_breadcrumbs(ui);
    update_nav_buttons(ui);
    select_sidebar_for(ui, &dest);
    reload(ui);
}

fn update_nav_buttons(ui: &Ui) {
    ui.back_btn.set_sensitive(!ui.back_stack.borrow().is_empty());
    ui.fwd_btn.set_sensitive(!ui.fwd_stack.borrow().is_empty());
    let cur = ui.current.borrow().clone();
    ui.up_btn.set_sensitive(
        cur != backend::TRASH_URI && Path::new(&cur).parent().is_some(),
    );
    ui.empty_trash_btn.set_visible(cur == backend::TRASH_URI);
}

fn build_breadcrumbs(ui: &Rc<Ui>) {
    while let Some(child) = ui.path_box.first_child() {
        ui.path_box.remove(&child);
    }
    let cur = ui.current.borrow().clone();
    if cur == backend::TRASH_URI {
        let l = gtk4::Label::new(Some("Trash"));
        l.add_css_class("title-4");
        ui.path_box.append(&l);
        return;
    }
    let path = PathBuf::from(&cur);
    let mut crumbs: Vec<(String, PathBuf)> = vec![("/".into(), PathBuf::from("/"))];
    let mut acc = PathBuf::from("/");
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            acc.push(os);
            crumbs.push((os.to_string_lossy().into_owned(), acc.clone()));
        }
    }
    for (i, (label, target)) in crumbs.iter().enumerate() {
        if i > 0 {
            let sep = gtk4::Label::new(Some("/"));
            sep.add_css_class("dim-label");
            ui.path_box.append(&sep);
        }
        let is_last = i + 1 == crumbs.len();
        let btn = gtk4::Button::with_label(label);
        btn.add_css_class("flat");
        if is_last {
            btn.add_css_class("suggested-action");
        }
        let ui_c = ui.clone();
        let dest = target.to_string_lossy().into_owned();
        btn.connect_clicked(move |_| navigate(&ui_c, dest.clone(), true));
        ui.path_box.append(&btn);
    }
}

fn reload(ui: &Rc<Ui>) {
    let cur = ui.current.borrow().clone();
    let kind = *ui.sort_kind.borrow();
    let asc = *ui.ascending.borrow();
    let ui_c = ui.clone();
    blocking(
        move || {
            let res = if cur == backend::TRASH_URI {
                backend::list_trash(kind, asc)
            } else {
                backend::list_local(Path::new(&cur), kind, asc)
            };
            let free = if cur == backend::TRASH_URI {
                None
            } else {
                backend::free_space(Path::new(&cur))
            };
            (res, free)
        },
        move |res| {
            let (res, free) = res;
            match res {
                Ok(entries) => {
                    *ui_c.all_entries.borrow_mut() = entries;
                    if let Some((free, total)) = free {
                        ui_c.free_label.set_text(&format!(
                            "{} free of {}",
                            backend::fmt_size(free),
                            backend::fmt_size(total)
                        ));
                    } else {
                        ui_c.free_label.set_text("");
                    }
                    render(&ui_c);
                }
                Err(e) => {
                    ui_c.status_label.set_text(&format!("Cannot open: {e}"));
                }
            }
        },
    );
}

fn visible_filtered(ui: &Ui) -> Vec<Entry> {
    let q = ui.search.text().to_lowercase();
    let show_hidden = *ui.show_hidden.borrow();
    ui.all_entries
        .borrow()
        .iter()
        .filter(|e| (show_hidden || !e.hidden) && (q.is_empty() || e.name.to_lowercase().contains(&q)))
        .cloned()
        .collect()
}

fn entry_image(entry: &Entry, pixel_size: i32) -> gtk4::Image {
    if entry.is_dir {
        return gtk4::Image::builder()
            .icon_name("folder-symbolic")
            .pixel_size(pixel_size)
            .build();
    }
    match &entry.icon {
        Some(name) if name.starts_with('/') => gtk4::Image::builder()
            .file(name.as_str())
            .pixel_size(pixel_size)
            .build(),
        Some(name) => gtk4::Image::builder()
            .icon_name(name.as_str())
            .pixel_size(pixel_size)
            .build(),
        None => gtk4::Image::builder()
            .icon_name("text-x-generic-symbolic")
            .pixel_size(pixel_size)
            .build(),
    }
}

fn thumb_or_icon(ui: &Rc<Ui>, entry: &Entry, pixel_size: i32) -> gtk4::Image {
    let img = entry_image(entry, pixel_size);
    let needs_thumb = entry.local_path.is_some()
        && (entry.mime.starts_with("image/") || entry.mime.starts_with("video/"));
    if needs_thumb {
        let cache = backend::thumbnail_path_for_uri(&entry.uri);
        if cache.exists() {
            return gtk4::Image::builder()
                .file(cache.to_string_lossy().as_ref())
                .pixel_size(pixel_size)
                .build();
        }
        // Generate in background, swap in when ready.
        let entry_c = entry.clone();
        let img_c = img.clone();
        blocking(
            move || backend::generate_thumbnail(&entry_c),
            move |res| {
                if let Some(p) = res {
                    img_c.set_from_file(Some(p.to_string_lossy().as_ref()));
                }
            },
        );
        let _ = ui;
    }
    img
}

fn render(ui: &Rc<Ui>) {
    let visible = visible_filtered(ui);
    *ui.visible_entries.borrow_mut() = visible.clone();
    let zoom = ZOOMS[*ui.zoom_index.borrow()];
    let selected = ui.selected_uris.borrow().clone();

    // Grid view
    while let Some(child) = ui.grid.first_child() {
        ui.grid.remove(&child);
    }
    for entry in &visible {
        let img = thumb_or_icon(ui, entry, zoom);
        if entry.is_dir || entry.icon.is_some() || entry.local_path.is_none() {
            // entry_image already chose; keep img as-is.
        }
        let name_lab = gtk4::Label::new(Some(&entry.name));
        name_lab.set_wrap(true);
        name_lab.set_justify(gtk4::Justification::Center);
        name_lab.set_lines(2);
        name_lab.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        name_lab.set_width_chars(1);
        let bx = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        bx.set_margin_start(8);
        bx.set_margin_end(8);
        bx.set_margin_top(10);
        bx.set_margin_bottom(10);
        bx.append(&img);
        bx.append(&name_lab);
        let child = gtk4::FlowBoxChild::new();
        child.set_child(Some(&bx));
        child.set_tooltip_text(Some(&entry.name));
        attach_context_gesture(ui, bx.upcast_ref::<gtk4::Widget>(), entry.clone());
        ui.grid.append(&child);
        if selected.contains(&entry.uri) {
            ui.grid.select_child(&child);
        }
    }

    // List view
    while let Some(child) = ui.list.first_child() {
        ui.list.remove(&child);
    }
    for entry in &visible {
        let img = thumb_or_icon(ui, entry, 20);
        let name_lab = gtk4::Label::new(Some(&entry.name));
        name_lab.set_hexpand(true);
        name_lab.set_xalign(0.0);
        name_lab.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        name_lab.set_width_chars(1);
        let size_lab = gtk4::Label::new(Some(&if entry.is_dir {
            "—".into()
        } else {
            backend::fmt_size(entry.size)
        }));
        size_lab.add_css_class("dim-label");
        let type_lab = gtk4::Label::new(Some(&backend::kind_label(&entry.mime, entry.is_dir)));
        type_lab.add_css_class("dim-label");
        type_lab.set_width_chars(18);
        type_lab.set_xalign(0.0);
        type_lab.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        let date_lab = gtk4::Label::new(Some(&backend::fmt_modified(entry.modified)));
        date_lab.add_css_class("dim-label");
        let bx = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        bx.set_hexpand(true);
        bx.set_margin_start(10);
        bx.set_margin_end(10);
        bx.set_margin_top(6);
        bx.set_margin_bottom(6);
        bx.append(&img);
        bx.append(&name_lab);
        bx.append(&size_lab);
        bx.append(&type_lab);
        bx.append(&date_lab);
        let row = gtk4::ListBoxRow::new();
        row.set_activatable(true);
        row.set_child(Some(&bx));
        attach_context_gesture(ui, bx.upcast_ref::<gtk4::Widget>(), entry.clone());
        ui.list.append(&row);
        if selected.contains(&entry.uri) {
            ui.list.select_row(Some(&row));
        }
    }

    // Status bar
    let sel = selected_entries(ui);
    let total = visible.len();
    if sel.is_empty() {
        ui.status_label.set_text(&format!(
            "{} item{}",
            total,
            if total == 1 { "" } else { "s" }
        ));
    } else if sel.len() == 1 {
        let e = &sel[0];
        ui.status_label.set_text(&format!(
            "1 selected: {} ({})",
            e.name,
            if e.is_dir { "Folder".to_string() } else { backend::fmt_size(e.size) }
        ));
    } else {
        let bytes: u64 = sel.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
        ui.status_label
            .set_text(&format!("{} selected ({})", sel.len(), backend::fmt_size(bytes)));
    }
}

fn selected_entries(ui: &Rc<Ui>) -> Vec<Entry> {
    let visible = ui.visible_entries.borrow();
    let mut out = Vec::new();
    if ui.stack.visible_child_name().as_deref() == Some("grid") {
        for child in ui.grid.selected_children() {
            if let Some(e) = visible.get(child.index() as usize) {
                out.push(e.clone());
            }
        }
    } else {
        for row in ui.list.selected_rows() {
            if let Some(e) = visible.get(row.index() as usize) {
                out.push(e.clone());
            }
        }
    }
    out
}

fn capture_selection(ui: &Rc<Ui>) {
    let sel: HashSet<String> = selected_entries(ui).iter().map(|e| e.uri.clone()).collect();
    *ui.selected_uris.borrow_mut() = sel;
}

fn ensure_selected(ui: &Rc<Ui>, clicked: &Entry) {
    if selected_entries(ui).iter().any(|e| e.uri == clicked.uri) {
        capture_selection(ui);
        return;
    }
    if ui.stack.visible_child_name().as_deref() == Some("grid") {
        ui.grid.unselect_all();
        if let Some(idx) = ui
            .visible_entries
            .borrow()
            .iter()
            .position(|e| e.uri == clicked.uri)
        {
            if let Some(child) = ui.grid.child_at_index(idx as i32) {
                ui.grid.select_child(&child);
            }
        }
    } else {
        ui.list.unselect_all();
        if let Some(idx) = ui
            .visible_entries
            .borrow()
            .iter()
            .position(|e| e.uri == clicked.uri)
        {
            if let Some(row) = ui.list.row_at_index(idx as i32) {
                ui.list.select_row(Some(&row));
            }
        }
    }
    capture_selection(ui);
}

fn attach_context_gesture(ui: &Rc<Ui>, widget: &gtk4::Widget, entry: Entry) {
    let gesture = gtk4::GestureClick::new();
    gesture.set_button(3);
    let ui_c = ui.clone();
    let widget_c = widget.clone();
    gesture.connect_pressed(move |_, _, _, _| {
        ensure_selected(&ui_c, &entry);
        let targets = selected_entries(&ui_c);
        show_context_menu(&ui_c, targets, &widget_c);
    });
    widget.add_controller(gesture);
}

fn activate_entry(ui: &Rc<Ui>, entry: &Entry) {
    if *ui.current.borrow() == backend::TRASH_URI {
        // Double-click in Trash restores.
        let ui_c = ui.clone();
        let uri = entry.uri.clone();
        blocking(
            move || backend::restore_trash(&[uri]),
            move |res| match res {
                Ok(()) => reload(&ui_c),
                Err(e) => error_dialog(&ui_c, &e),
            },
        );
        return;
    }
    if entry.is_dir {
        if let Some(p) = &entry.local_path {
            navigate(ui, p.to_string_lossy().into_owned(), true);
        }
        return;
    }
    let ui_c = ui.clone();
    let uri = entry.uri.clone();
    let mime = entry.mime.clone();
    blocking(
        move || backend::launch_default(&uri, &mime),
        move |res| {
            if let Err(e) = res {
                error_dialog(&ui_c, &e);
            }
        },
    );
}

fn trash_selected(ui: &Rc<Ui>) {
    capture_selection(ui);
    let sel = selected_entries(ui);
    if sel.is_empty() {
        return;
    }
    let uris: Vec<String> = sel.iter().map(|e| e.uri.clone()).collect();
    let ui_c = ui.clone();
    blocking(
        move || backend::trash_uris(&uris),
        move |res| match res {
            Ok(()) => {
                ui_c.selected_uris.borrow_mut().clear();
                reload(&ui_c);
            }
            Err(e) => error_dialog(&ui_c, &e),
        },
    );
}

fn paste_clipboard(ui: &Rc<Ui>) {
    let cur = ui.current.borrow().clone();
    if cur == backend::TRASH_URI {
        return;
    }
    let Some((sources, cut)) = ui.clipboard.borrow().clone() else {
        return;
    };
    let ui_c = ui.clone();
    let dest = PathBuf::from(&cur);
    blocking(
        move || backend::paste_paths(&sources, &dest, cut),
        move |res| match res {
            Ok(()) => {
                if cut {
                    *ui_c.clipboard.borrow_mut() = None;
                }
                reload(&ui_c);
            }
            Err(e) => error_dialog(&ui_c, &e),
        },
    );
}

fn rename_entry(ui: &Rc<Ui>, entry: &Entry) {
    let Some(path) = entry.local_path.clone() else { return };
    let ui2 = ui.clone();
    text_dialog(
        ui,
        "Rename",
        "New name:",
        &entry.name,
        "Rename",
        move |new_name| {
            blocking(
                move || backend::rename_local(&path, &new_name),
                move |res| match res {
                    Ok(()) => reload(&ui2),
                    Err(e) => error_dialog(&ui2, &e),
                },
            );
        },
    );
}

fn delete_permanent_entries(ui: &Rc<Ui>, targets: Vec<Entry>) {
    let uris: Vec<String> = targets.iter().map(|e| e.uri.clone()).collect();
    let what = if targets.len() == 1 {
        format!("“{}”", targets[0].name)
    } else {
        format!("{} items", targets.len())
    };
    let ui2 = ui.clone();
    confirm(
        ui,
        "Delete permanently?",
        &format!("{what} will be permanently deleted. This cannot be undone."),
        "Delete Permanently",
        move || {
            blocking(
                move || backend::delete_permanent(&uris),
                move |res| match res {
                    Ok(()) => {
                        ui2.selected_uris.borrow_mut().clear();
                        reload(&ui2);
                    }
                    Err(e) => error_dialog(&ui2, &e),
                },
            );
        },
    );
}

fn modal_dialog(ui: &Ui, title: &str, buttons: &[(&str, gtk4::ResponseType)]) -> gtk4::Dialog {
    let dialog = gtk4::Dialog::builder()
        .title(title)
        .modal(true)
        .transient_for(&ui.window)
        .build();
    for (label, resp) in buttons {
        dialog.add_button(label, *resp);
    }
    dialog
}

fn properties_dialog(ui: &Rc<Ui>, entry: &Entry) {
    let ui_c = ui.clone();
    let entry_c = entry.clone();
    let entry_work = entry_c.clone();
    blocking(
        move || {
            // Directory size/count computed off-thread.
            let mut count = 0u64;
            let mut bytes = 0u64;
            if entry_work.is_dir {
                if let Some(root) = &entry_work.local_path {
                    let mut stack = vec![root.clone()];
                    while let Some(d) = stack.pop() {
                        if let Ok(rd) = std::fs::read_dir(&d) {
                            for e in rd.flatten() {
                                count += 1;
                                let p = e.path();
                                if p.is_dir() {
                                    stack.push(p);
                                } else if let Ok(m) = e.metadata() {
                                    bytes += m.len();
                                }
                            }
                        }
                    }
                }
            }
            (count, bytes)
        },
        move |res| {
            let (count, bytes) = res;
            let mut lines = vec![
                format!("Name:     {}", entry_c.name),
                format!("Type:     {}", backend::kind_label(&entry_c.mime, entry_c.is_dir)),
                format!("Location: {}", entry_c.local_path.as_ref().map(|p| p.parent().map(|x| x.display().to_string()).unwrap_or_default()).unwrap_or_else(|| "Trash".into())),
                format!("Modified: {}", backend::fmt_modified(entry_c.modified)),
            ];
            if entry_c.is_dir {
                lines.push(format!("Contains: {} items", count));
                if count > 0 {
                    lines.push(format!("Size:     {}", backend::fmt_size(bytes)));
                }
            } else {
                lines.push(format!("Size:     {}", backend::fmt_size(entry_c.size)));
                lines.push(format!("MIME:     {}", entry_c.mime));
            }
            if let Some(orig) = &entry_c.orig_path {
                lines.push(format!("Original: {}", orig));
            }
            let dialog = modal_dialog(&ui_c, "Properties", &[("Close", gtk4::ResponseType::Accept)]);
            let lab = gtk4::Label::new(Some(&lines.join("\n")));
            lab.set_xalign(0.0);
            lab.set_margin_start(18);
            lab.set_margin_end(18);
            lab.set_margin_top(12);
            lab.set_margin_bottom(12);
            dialog.content_area().append(&lab);
            dialog.connect_response(|d, _| d.close());
            dialog.present();
        },
    );
}

fn open_with_dialog(ui: &Rc<Ui>, entry: &Entry) {
    let apps = backend::apps_for_mime(&entry.mime);
    if apps.is_empty() {
        error_dialog(ui, &format!("No apps registered for {}", entry.mime));
        return;
    }
    let dialog = modal_dialog(ui, "Open With", &[("Cancel", gtk4::ResponseType::Reject)]);
    let list = gtk4::ListBox::new();
    list.set_selection_mode(gtk4::SelectionMode::Single);
    for app in &apps {
        let img = match app.icon() {
            Some(icon) => gtk4::Image::builder().gicon(&icon).pixel_size(24).build(),
            None => gtk4::Image::builder()
                .icon_name("application-x-executable")
                .pixel_size(24)
                .build(),
        };
        let lab = gtk4::Label::new(Some(&app.name()));
        lab.set_xalign(0.0);
        lab.set_hexpand(true);
        let bx = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        bx.set_margin_start(10);
        bx.set_margin_end(10);
        bx.set_margin_top(6);
        bx.set_margin_bottom(6);
        bx.append(&img);
        bx.append(&lab);
        let row = gtk4::ListBoxRow::new();
        row.set_child(Some(&bx));
        list.append(&row);
    }
    let scroll = gtk4::ScrolledWindow::builder()
        .child(&list)
        .min_content_height(220)
        .min_content_width(320)
        .build();
    dialog.content_area().append(&scroll);
    let ui_c = ui.clone();
    let uri2 = entry.uri.clone();
    let apps2 = apps.clone();
    let dialog2 = dialog.clone();
    list.connect_row_activated(move |_, row| {
        let idx = row.index() as usize;
        if let Some(app) = apps2.get(idx) {
            // AppInfo is not Send; launch on the UI thread (it spawns
            // the app process and returns promptly).
            if let Err(e) = backend::launch_with_app(app, &uri2) {
                error_dialog(&ui_c, &e);
            }
        }
        dialog2.close();
    });
    dialog.connect_response(|d, _| d.close());
    dialog.present();
}

fn show_context_menu(ui: &Rc<Ui>, targets: Vec<Entry>, anchor: &gtk4::Widget) {
    let in_trash = *ui.current.borrow() == backend::TRASH_URI;
    let single = if targets.len() == 1 { Some(targets[0].clone()) } else { None };

    let bx = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    bx.set_margin_start(6);
    bx.set_margin_end(6);
    bx.set_margin_top(6);
    bx.set_margin_bottom(6);
    bx.set_size_request(210, -1);

    let popover = gtk4::Popover::builder()
        .child(&bx)
        .has_arrow(false)
        .autohide(true)
        .build();
    popover.set_parent(anchor);

    let add_btn = |label: &str, icon: &str, sensitive: bool, handler: Box<dyn Fn(&Rc<Ui>) + 'static>| {
        let btn = gtk4::Button::builder()
            .label(label)
            .icon_name(icon)
            .sensitive(sensitive)
            .hexpand(true)
            .build();
        btn.add_css_class("flat");
        let ui_c = ui.clone();
        let pop = popover.clone();
        btn.connect_clicked(move |_| {
            pop.popdown();
            handler(&ui_c);
        });
        bx.append(&btn);
    };
    let add_sep = |bx: &gtk4::Box| {
        bx.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    };

    if in_trash {
        add_btn("Restore", "document-revert-symbolic", !targets.is_empty(), Box::new(|ui| {
            let uris: Vec<String> = selected_entries(ui).iter().map(|e| e.uri.clone()).collect();
            let ui2 = ui.clone();
            blocking(
                move || backend::restore_trash(&uris),
                move |res| match res {
                    Ok(()) => reload(&ui2),
                    Err(e) => error_dialog(&ui2, &e),
                },
            );
        }));
    } else {
        add_btn("Open", "document-open-symbolic", single.is_some(), Box::new(|ui| {
            if let Some(e) = selected_entries(ui).first().cloned() {
                activate_entry(ui, &e);
            }
        }));
        let can_open_with = single.as_ref().map_or(false, |e| !e.is_dir);
        let single_c = single.clone();
        add_btn("Open With…", "application-x-executable", can_open_with, Box::new(move |ui| {
            if let Some(e) = &single_c {
                open_with_dialog(ui, e);
            }
        }));
        add_sep(&bx);
        let local_ok = !targets.is_empty() && targets.iter().all(|e| e.local_path.is_some());
        add_btn("Cut", "edit-cut-symbolic", local_ok, Box::new(|ui| {
            capture_selection(ui);
            let paths: Vec<PathBuf> = selected_entries(ui).iter().filter_map(|e| e.local_path.clone()).collect();
            *ui.clipboard.borrow_mut() = Some((paths, true));
        }));
        add_btn("Copy", "edit-copy-symbolic", local_ok, Box::new(|ui| {
            capture_selection(ui);
            let paths: Vec<PathBuf> = selected_entries(ui).iter().filter_map(|e| e.local_path.clone()).collect();
            *ui.clipboard.borrow_mut() = Some((paths, false));
        }));
        let has_clip = ui.clipboard.borrow().is_some();
        add_btn("Paste", "edit-paste-symbolic", has_clip, Box::new(|ui| paste_clipboard(ui)));
        add_btn("Rename", "edit-rename-symbolic", single.is_some(), Box::new(|ui| {
            if let Some(e) = selected_entries(ui).first().cloned() {
                rename_entry(ui, &e);
            }
        }));
        add_btn("Move to Trash", "user-trash-symbolic", !targets.is_empty(), Box::new(|ui| trash_selected(ui)));
    }

    add_btn("Delete Permanently…", "edit-delete-symbolic", !targets.is_empty(), Box::new(|ui| {
        let sel = selected_entries(ui);
        delete_permanent_entries(ui, sel);
    }));
    add_sep(&bx);
    let single2 = single.clone();
    add_btn("Properties", "document-properties-symbolic", single.is_some(), Box::new(move |ui| {
        if let Some(e) = &single2 {
            properties_dialog(ui, e);
        }
    }));
    if !in_trash {
        let single3 = single.clone();
        let ui_cur = ui.current.borrow().clone();
        add_btn("Open Terminal Here", "utilities-terminal-symbolic", true, Box::new(move |_ui| {
            let dir = match &single3 {
                Some(e) if e.is_dir => e.local_path.clone().unwrap_or_else(|| PathBuf::from(&ui_cur)),
                Some(e) => e.local_path.as_ref().and_then(|p| p.parent().map(|x| x.to_path_buf())).unwrap_or_else(|| PathBuf::from(&ui_cur)),
                None => PathBuf::from(&ui_cur),
            };
            backend::open_terminal_here(&dir);
        }));
    }

    popover.popup();
}

fn text_dialog(
    ui: &Rc<Ui>,
    title: &str,
    label_text: &str,
    initial: &str,
    confirm_label: &str,
    on_submit: impl FnOnce(String) + 'static,
) {
    let dialog = modal_dialog(
        ui,
        title,
        &[(confirm_label, gtk4::ResponseType::Accept), ("Cancel", gtk4::ResponseType::Reject)],
    );
    let lab = gtk4::Label::new(Some(label_text));
    lab.set_xalign(0.0);
    let entry = gtk4::Entry::builder().text(initial).activates_default(true).build();
    entry.select_region(0, -1);
    let bx = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    bx.set_margin_start(18);
    bx.set_margin_end(18);
    bx.set_margin_top(12);
    bx.set_margin_bottom(12);
    bx.append(&lab);
    bx.append(&entry);
    dialog.content_area().append(&bx);
    entry.grab_focus();
    let on_submit = std::cell::RefCell::new(Some(on_submit));
    dialog.connect_response(move |d, resp| {
        if resp == gtk4::ResponseType::Accept {
            if let Some(f) = on_submit.borrow_mut().take() {
                f(entry.text().to_string());
            }
        }
        d.close();
    });
    dialog.present();
}

fn confirm(
    ui: &Rc<Ui>,
    title: &str,
    detail: &str,
    confirm_label: &str,
    on_yes: impl FnOnce() + 'static,
) {
    let dialog = gtk4::AlertDialog::builder()
        .message(title)
        .detail(detail)
        .buttons(vec!["Cancel", confirm_label])
        .build();
    let window = ui.window.clone();
    glib::MainContext::default().spawn_local(async move {
        let resp = dialog.choose_future(Some(&window)).await;
        if matches!(resp, Ok(1)) {
            on_yes();
        }
    });
}

fn error_dialog(ui: &Rc<Ui>, msg: &str) {
    let dialog = gtk4::AlertDialog::builder()
        .message("Something went wrong")
        .detail(msg)
        .buttons(vec!["OK"])
        .build();
    let window = ui.window.clone();
    glib::MainContext::default().spawn_local(async move {
        let _ = dialog.choose_future(Some(&window)).await;
    });
}

fn handle_key(ui: &Rc<Ui>, key: gtk4::gdk::Key, state: gtk4::gdk::ModifierType) -> bool {
    use gtk4::gdk::Key;
    let ctrl = state.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
    let shift = state.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
    match key {
        Key::Delete | Key::KP_Delete => {
            if shift {
                let targets = {
                    ensure_selection_captured(ui);
                    selected_entries(ui)
                };
                if !targets.is_empty() {
                    delete_permanent_entries(ui, targets);
                }
            } else {
                trash_selected(ui);
            }
            true
        }
        Key::F2 => {
            let sel = selected_entries(ui);
            if sel.len() == 1 && sel[0].local_path.is_some() {
                rename_entry(ui, &sel[0]);
            }
            true
        }
        _ if ctrl => {
            let ch = key.to_unicode().map(|c| c.to_ascii_lowercase()).unwrap_or('\0');
            match ch {
                'c' => {
                    capture_selection(ui);
                    let paths: Vec<PathBuf> = selected_entries(ui).iter().filter_map(|e| e.local_path.clone()).collect();
                    if !paths.is_empty() {
                        *ui.clipboard.borrow_mut() = Some((paths, false));
                    }
                    true
                }
                'x' => {
                    capture_selection(ui);
                    let paths: Vec<PathBuf> = selected_entries(ui).iter().filter_map(|e| e.local_path.clone()).collect();
                    if !paths.is_empty() {
                        *ui.clipboard.borrow_mut() = Some((paths, true));
                    }
                    true
                }
                'v' => {
                    paste_clipboard(ui);
                    true
                }
                'a' => {
                    if ui.stack.visible_child_name().as_deref() == Some("grid") {
                        ui.grid.select_all();
                    } else {
                        ui.list.select_all();
                    }
                    capture_selection(ui);
                    true
                }
                'l' => {
                    ui.search.grab_focus();
                    true
                }
                _ => false,
            }
        }
        _ => false,
    }
}

fn ensure_selection_captured(ui: &Rc<Ui>) {
    capture_selection(ui);
}
