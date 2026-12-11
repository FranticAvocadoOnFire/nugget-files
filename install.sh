#!/bin/sh
# Install Nugget Files (user-local): binary, folder+gem icon, and
# .desktop entry. Also registers as the default inode/directory
# handler in ~/.config/mimeapps.list.
#
# Usage: ./install.sh [--no-build]
set -eu
cd "$(dirname "$0")"

if [ "${1:-}" != "--no-build" ]; then
    cargo build --release
fi
BIN=""
for cand in target/release/nugget-files ../nugget/target/release/nugget-files; do
    if [ -x "$cand" ]; then BIN="$cand"; break; fi
done
test -n "$BIN" || { echo "nugget-files binary missing — run cargo build --release first" >&2; exit 1; }

install -Dm755 "$BIN" "$HOME/.local/bin/nugget-files"
install -Dm644 assets/org.greennugget.Files.svg \
    "$HOME/.local/share/icons/hicolor/scalable/apps/org.greennugget.Files.svg"
install -Dm644 assets/org.greennugget.Files.desktop \
    "$HOME/.local/share/applications/org.greennugget.Files.desktop"
mkdir -p "$HOME/.config"
printf '[Default Applications]\ninode/directory=org.greennugget.Files.desktop\n' \
    >> "$HOME/.config/mimeapps.list" 2>/dev/null || true

command -v gtk-update-icon-cache >/dev/null 2>&1 && \
    gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
command -v update-desktop-database >/dev/null 2>&1 && \
    update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

echo "Installed: ~/.local/bin/nugget-files + icon + desktop entry"
echo "Launch it from your app launcher as 'Nugget Files', or run: nugget-files"
