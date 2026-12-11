#![allow(deprecated)] // GtkDialog (deprecated since 4.10) used for simple modal dialogs; migration noted in roadmap
//! Nugget Files — GreenNugget's file manager (Rust/GTK4, blueprint §8).
//! Nemo-inspired UI: breadcrumb path bar, Places/Devices sidebar,
//! grid + list views, status bar, right-click context menu.

mod backend;
mod ui;

fn main() {
    ui::run();
}
