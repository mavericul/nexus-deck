#!/usr/bin/env bash
# Instalează NexusDeck (Slint) pentru utilizatorul curent, fără pachet: binarul în ~/.local/bin,
# intrarea din meniu și iconițele în ~/.local/share. Rulează din rădăcina repo-ului:
#   bash prototypes/bp-slint/packaging/install-local.sh            # instalează
#   bash prototypes/bp-slint/packaging/install-local.sh --remove   # dezinstalează
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="$HOME/.local/bin/nexusdeck"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icons="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"

if [[ "${1:-}" == "--remove" ]]; then
  rm -f "$bin" "$apps/nexusdeck.desktop" "$icons/scalable/apps/nexusdeck.svg"
  for s in 32 64 128 256 512; do rm -f "$icons/${s}x${s}/apps/nexusdeck.png"; done
  echo "NexusDeck a fost dezinstalat (setările din ~/.config/nexusdeck au rămas)."
  exit 0
fi

cargo build --release --manifest-path "$here/Cargo.toml"
install -Dm755 "$here/target/release/nexusdeck" "$bin"
install -Dm644 "$here/packaging/nexusdeck.desktop" "$apps/nexusdeck.desktop"
# Exec cu calea completă: ~/.local/bin nu e mereu în PATH-ul sesiunii grafice
sed -i "s|^Exec=nexusdeck|Exec=$bin|" "$apps/nexusdeck.desktop"
for s in 32 64 128 256 512; do
  install -Dm644 "$here/assets/icons/${s}x${s}.png" "$icons/${s}x${s}/apps/nexusdeck.png"
done
install -Dm644 "$here/assets/icons/nexusdeck.svg" "$icons/scalable/apps/nexusdeck.svg"
command -v update-desktop-database >/dev/null && update-desktop-database -q "$apps" || true
echo "NexusDeck $("$bin" --version | cut -d' ' -f2) instalat: $bin"
