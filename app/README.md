# NexusDeck 2 (Slint)

The NexusDeck app: a natively drawn interface (Slint, OpenGL), with no WebView, on top of the logic
in `crates/nexusdeck-core`. It has the desktop view (the library and the game page) and Big Picture,
in the same window. It runs on Linux and Windows (on Windows, Linux-only options such as runners,
Wine prefixes, GameMode or MangoHud are hidden; `NEXUSDECK_WINDOWS_UI=1` shows the Windows interface
on Linux too). The Tauri app (1.x) is archived in the `tauri-legacy` branch.

It uses the real library (`~/.config/nexusdeck/games.json`) and launches games through Steam,
Proton / Wine, Epic, GOG and emulators, with hooks, Gamescope and MangoHud. After every session it
saves the play time and the last run to `games.json` (the file is read again before writing, so
changes made in the meantime are not lost). Steam's play history fills in the "Continue playing"
row (in memory only).

## Settings: `~/.config/nexusdeck/settings.json`

The theme, the language, Launcher Config and the quick settings live in
`~/.config/nexusdeck/settings.json` (a JSON object with the same keys as the Tauri app:
`nexus_theme_config`, `nexus_language`, `nexusdeck_ui_config`, `nexus_bp_system_state_v1` and so on).
On the first start, if the file doesn't exist, the settings are imported once from the localStorage
of the Tauri 1.x app (`~/.local/share/com.andrei.nexus-deck`), which is left untouched. To redo the
import, delete `settings.json`. The library (`games.json`) and `tray_settings.json` are the same as
in the Tauri app. The `NEXUSDECK_SETTINGS` variable changes the path (for tests).

## Look and feel: same theme, same fonts, same language

- **The theme** (the presets and your own themes from Theme Studio) is stored in the settings
  (above). Without settings, Nexus Dark is used.
- **Fonts**: Chakra Petch for headings, tabs and the logo, Manrope for text (`ui/fonts`, with the
  OFL licences next to them). The text font can be changed in Launcher Config → Interface (Inter,
  Plus Jakarta Sans, DM Sans, Outfit, Nunito or the system font); headings stay Chakra Petch.
- **Texts** are in `ui/i18n.json` (English, German, Spanish, French, Italian, Polish, Portuguese, Romanian and
  Ukrainian; a key with the `_win` suffix replaces the text on Windows; plural forms use the
  `.one`, `.few` and `.many` suffixes, picked per language in `src/ui_settings.rs`). The bundled
  Manrope and Inter include Cyrillic; Chakra Petch has none, so Ukrainian headings use the system font.
- **Blur**: Slint has no `backdrop-filter`, so when a window or a context menu opens, the app takes
  a capture of the window without the new layer, blurs it in Rust (the equivalent of `blur(16px)`)
  and puts it under the overlay (`src/backdrop.rs`). The capture is redone when you resize the
  window, change the theme, the font, the scale or the language, or toggle the setting.
  **Performance Mode** (Launcher Config → Interface) turns off the blur (opaque backgrounds),
  animations and the glow shadow on cards.
- **Font size** and **interface scaling** from Launcher Config apply immediately.
- **Windows** open and close with a fade (opening: scale 0.95 → 1, 250 ms; closing: 150 ms).
  Tux Runner doesn't close on a click outside it.
- **Tooltips** on the Dashboard and game page charts ("Nov 28: 1h 20m"), on the game page badges and
  on the ⓘ buttons replace the HTML `title` attribute, which Slint doesn't have.
- **Icons** are Lucide icons (`ui/icons`).
- **Messages from `nexusdeck-core`** (errors, install progress) are written in Romanian; in any
  other language they are translated to English by pattern in `src/core_msgs.rs`.
- **Navigation sounds** play only in Big Picture.
- **Button glyphs** in the bottom bar follow the controller: Xbox (A B X Y), PlayStation (✕ ○ □ △),
  Nintendo.

## Running

```
cd app
cargo run --release                           # desktop view, in a window
cargo run --release -- --bp                   # straight into Big Picture (fullscreen)
cargo run --release -- --bp --windowed        # Big Picture in a window
cargo run --release -- --theme emerald-matrix --lang ro
cargo run --release -- --launch steam_570          # launches a game (like the app's shortcuts)
```

`--theme` takes a preset ID (`nexus-default`, `cyber-crimson`, `emerald-matrix`, `nordic-frost`,
`daylight-clean`, `sakura-blossom`, `mint-breeze`), `--lang` is `en` or `ro`. The first build takes
a few minutes. The final binary is `target/release/nexusdeck`. `--background` starts in the tray
only; `--version` prints the version.

## Installing and packages

The version is the one in `Cargo.toml` (currently `2.4.3`), also shown in the top bar.

- **Locally, without a package**: `bash app/packaging/install-local.sh` (from the repository root)
  puts the binary in `~/.local/bin` and the menu entry and icons in `~/.local/share`. `--remove`
  deletes them.
- **Arch / CachyOS**: `packaging/PKGBUILD` builds from the `native-v<version>` tag
  (`makepkg -si`). The package is called `nexusdeck`.
- **GitHub release**: a `native-v2.4.3` tag starts `.github/workflows/release-native.yml`. It tests
  `nexusdeck-core`; on Linux it builds the archive (binary, `.desktop`, icons) with the PKGBUILD
  (Arch container) and the AppImage (Ubuntu 22.04); on Windows, the Inno Setup installer
  (`packaging/windows/nexusdeck.iss`) and the portable `.zip`. Every file has its SHA-256 checksum
  next to it. Run manually (without a tag), it keeps the builds as artifacts.
- **Windows**: the installer puts NexusDeck in `%LOCALAPPDATA%\Programs\NexusDeck` (or, if you
  choose, for all users), with Start Menu shortcuts (Big Picture included) and an uninstaller. The
  in-app update downloads the new installer, verifies it and runs it silently, then NexusDeck
  restarts. The `.zip` version doesn't update itself.
- **The menu entry** (`packaging/nexusdeck.desktop`) has a "Big Picture" action; the window's
  app_id is `nexusdeck`, so KDE shows its icon in the task bar.
- **Start in background** (Launcher Config → General) also starts NexusDeck in the tray when you
  log in: on Linux through `~/.config/autostart/nexusdeck.desktop`, on Windows through the
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` registry key. Turning it off removes it.
- **Resources** all live in `app`: icons in `assets/icons`, fonts in `ui/fonts`, translations in
  `ui/i18n.json`.

## Desktop view

- **Look**: the theme's colours and background pattern (grid, dots, diagonals, icons and so on, as
  set in Theme Centre); sidebar tabs and buttons coloured by the theme's accent.
- **Top bar**: the app version and the logo (both open "About NexusDeck", with system information),
  the Add Game menu, search (filters by title; Ctrl+F focuses it, Esc clears it), CPU / RAM and the
  Big Picture button.
- **Command palette** (Ctrl+K, or the hint in the search box): games, pages, actions and settings in
  one list (open a game, resync a store, switch grid / list, card size, check for updates…).
- **Keyboard**: arrows move between cards, Enter launches (or opens the page of a game that isn't
  installed), Esc / Backspace go back, Ctrl + / Ctrl − / Ctrl 0 change the card size.
- **Sidebar**: Installed / Favorites / Hidden with their game counts, the sources (Steam, Epic, GOG,
  Sideloaded, Emulation), collections (tags), Management and the Activity card (downloads and
  available updates).
- **Emulation**: one section per system and, at the end, "Ready systems · no ROMs" (systems with an
  emulator installed, with their folder and "Open folder", which creates it if it's missing).
  Wine Tools and "Run .exe in prefix" don't appear for emulated games.
- **Library**: grid or list, sorting (name, source, last played, play time), "Continue playing" on
  Installed, sections (installed / not installed for stores, one per system for Emulation). Covers
  of games that aren't installed are greyed out and regain their colour on hover. On each card:
  Play / Stop / Install, the favourite star and the state (running, installing). Covers load only
  when the card scrolls into view. Quick filters under the title (played in the last 30 days, never
  played, updates, not installed, ProtonDB Gold+, Linux native) show how many games match; an empty
  result explains why and offers the next step (clear search / filters, set up the store, add a
  game). Hiding, unfavouriting or removing from a collection shows a toast with Undo.
- **Game page** (click a card): the banner, Play / Stop / Install, the game folder, and badges for
  the source, ProtonDB, HowLongToBeat, size on disk, the runner, GameMode / MangoHud and tags.
  Three tabs:
  - **Overview**: "Ready to launch" (executable, runner, free space, save backup), the last 7 / 30
    days, play time, sessions and the per-day chart (an ⓘ button explains that sessions are
    recorded from v1.5.5 on), and "About" from Steam / PCGamingWiki (cached for 30 days).
  - **Saves & sessions**: save backups, recent sessions and notes, saved automatically.
  - **Settings** (right-click on a game, the gear on the card, or "Settings" on the page): the game
    settings, saved automatically as you type, with "Undo changes" back to how they were when the
    tab opened: title, executable, runner, prefix, emulation (emulator and RetroArch core),
    arguments, cover, GameMode / MangoHud, Epic / GOG cloud saves and the advanced options (DXVK,
    VKD3D, Esync, Fsync, FSR, BattlEye, EAC, Gamescope, DLL overrides, Winetricks, environment
    variables, launch scripts and profile import / export). Beside them: Library (favourite,
    Add to Collection, fetch cover art, hide / show, Epic update, remove from the library,
    optionally uninstalling its files) and Files & Wine (game folder, last launch log, run an .exe
    in the prefix, desktop shortcut, Add to Steam, and winecfg, registry, Task Manager, Control
    Panel and console; Proton runners use `proton runinprefix`).

  Esc or "Library" takes you back. "Add Game" opens the same settings in a window for a new game.
  Confirmations use the app's own dialog (Cancel / Yes / Delete).
- **Collections** (Settings tab → Add to Collection): tick or untick existing collections, or "New
  Collection / Edit..." for a comma-separated field plus the Backlog / Completed / Multiplayer / Co-Op
  presets; they show up under Collections in the sidebar, where hovering one lets you rename or
  delete it.
- **Automatic cover** (Settings tab → Fetch Cover Art): SteamGridDB (with `STEAMGRIDDB_API_KEY`) or Steam.
- **Epic updates**: on start, if legendary is installed, Epic games with an update get a badge on
  their card and "Update" in the Settings tab, with progress on the card.
- **Sidebar sources**: Steam / Lutris rescan and add new games; Epic and GOG open the login window
  (login page, code / address, Authenticate and Sync); a connected GOG account resyncs the library.
- **.exe installer** (Add Game → Install .exe Setup): name, file (Browse also fills in the name),
  runner and optional installer arguments (quotes group words, e.g. `-DXInstalled` for old EA games
  that think DirectX is missing); when it's done the game is added with the prefix it created, and a
  cover is fetched.
- **Install log** (like Lutris): while the installer runs, a window shows everything it and Wine
  write, following the end like a terminal, with Stop (stops everything in the prefix), Hide (the
  install keeps going), Copy and Open file. It's kept in `~/.local/share/nexusdeck/logs/<game>.install.log`
  and opens later from the game page (Files & Wine) or the right-click menu.
- **Emulator Manager** (Management, "Setup" next to Emulation, Add Game → Scan ROM folders): the ROM
  folder, creating missing folders, emulators (Flatpak install, picking the executable manually),
  systems (chosen emulator, RetroArch cores, BIOS import) and scanning ROMs into the library (ROMs
  that disappeared are marked as not installed).
- **Runner Manager**: installed runners (Proton / Wine, NexusDeck's own, the default), the default
  runner (saved in the app settings), deleting NexusDeck's runners, and downloading GE-Proton from
  GitHub with a progress banner (the build for this computer's CPU; `-aarch64` builds are skipped
  on x86_64 and runners for another CPU aren't listed).
- **Dashboard**: play stats and disk usage.
  - *Play Stats*: last 7 days / last 30 days / all time / sessions, the per-day chart for the chosen
    range, "Most played (all time)", a donut chart of the top 5 games for the chosen range (hover a
    game in the legend to highlight its slice and see its share), and the library by source.
  - *Storage & Cleanup*: games, prefixes, runners, Steam shader cache and Steam compatdata, with
    deletion of the ones nothing uses.
- **Launcher Config**: General (Big Picture on start, minimise when a game starts, tray, speed limit,
  GE-Proton notifications, Discord Rich Presence, library export / import), Performance (global
  GameMode / MangoHud, shader pre-compilation), Paths (game, prefix and backup folders), Interface
  (resource monitor, font, card size, scale). The language in General applies immediately. Settings are saved
  in the app settings, so both views stay in sync.
- **Theme Centre**: the gallery (presets, dark first and then light, each by text contrast; saved
  themes, which you can customise or delete), the Studio (live preview, a warning with a suggested
  shade when secondary text is below 4.5:1 contrast, name, contrast, colours with a colour wheel, background pattern and its
  icons), and .json import / export (exports go to Downloads). The theme applies immediately and is
  saved in the app settings, like custom themes. Pattern icons can be picked from every Lucide icon
  (categories, search by name or tag) or typed into the 3 slots; the data is in `ui/lucide.txt`.
- **Downloads** (bottom of the sidebar): progress, speed and ETA, pause / resume for Epic downloads
  (the pause survives a restart), cancel, and the queue (Epic + GOG, one at a time, at most 3). For
  an Epic game, Install first opens a window with the folder, the space needed / free and
  legendary's check.
- **Dependency assistant** (Wine, Winetricks, GameMode, MangoHud, legendary): shows on start if
  something is missing (with "Don't show automatically on start") and from Launcher Config; installs
  the ticked packages through the distribution's package manager or gives you the terminal command.
- **Tux Runner**: 5 quick clicks on the logo open the mini-game (Space / Up arrow / click to jump);
  the high score is kept in the app settings.
- **GE-Proton card** (bottom-right): 15 s after start, at most once every 6 hours, it announces a new
  release; "Skip this version" or Install (optionally making it the default runner and moving the
  games that used the old default onto it). It can be turned off in Launcher Config.
- **App update card** (bottom-right): when a newer `native-v*` release exists, "Install now" updates
  the AppImage or the Windows installer in place and restarts NexusDeck (other installs get "View
  release", which opens the release page), with a progress bar; "Install later" hides the card until
  the next start. Updates can also be checked from Launcher Config and from the quick settings.
- **On start**: GOG updates (after 10 s), the names of Steam games still called "Steam Game 123",
  ProtonDB ratings, and GOG / Epic cloud save sync messages.
- **Single instance and shortcuts**: `--launch <id>` starts the game; if NexusDeck is already
  running, the second start only forwards the request (or brings the window to the front). On
  Windows a named mutex decides which start is the first, so two starts at once still open a single
  window.
- **Tray** (Linux through libayatana-appindicator, Windows in the notification area): Open
  NexusDeck, Quick launch (the top 6 games by play time), Quit, in the app's language; "Close to
  tray" and "Start in background" from Launcher Config are respected.
- **Discord Rich Presence** (optional, Launcher Config → General): shows the game you're playing and
  for how long on your Discord profile.

## Big Picture

- **Tabs**: Installed, Favorites, Stores, Sideloaded, Emulation.
  - Installed has the Continue / Favorites / All games rows.
  - Stores has three levels: the stores (Steam, Epic, GOG), then a store's installed games plus a
    "Not installed" card (a mosaic of covers), and inside it the games that aren't installed. B goes
    back one level.
  - Sideloaded has the games that don't come from a store: Linux Native, Lutris and Windows games added
    by hand (Wine / Proton), one row each.
  - Emulation shows the systems first (PS2, SNES…), then the games of the chosen system.
- **Hero**: the source or the system and emulator, play time, last played, ProtonDB, runner,
  arguments; the Play / Install / Open button; the blurred background of the selected game.
- **Game options (X)**: Play / Install / Stop, Favorite, Manage (Hide, Browse local files, Last
  launch log, Uninstall, Remove from library), Properties, Cancel. Uninstall and Remove need a second
  press.
- **Properties**: Wine / Proton runner, GameMode, MangoHud, DXVK, VKD3D, Esync, Fsync, FSR, BattlEye,
  Easy Anti-Cheat; for emulated games, the emulator and RetroArch core.
- **Last launch log**, scrolled with the D-pad (LB / RB: one page).
- **Top bar**: network, the device battery (laptop / Steam Deck), the controller battery, the clock.
- **Dashboard** (R3, D, or the chart icon in the top bar): its own screen with the same data as
  the desktop Dashboard, sized for a TV: last 7 / 30 days, all time and sessions, the per-day chart
  with an hour axis (A switches between 7 and 30 days; left / right picks a day and shows its exact
  time, and on 7 days every bar has its time on top), the most played games, the disks with their
  free space and the library counts. B closes it.
- **Animations** (off in Performance mode): the rows and the hero slide in from the side of the
  tab you move to, the hero text fades in when the selection changes, the game options, properties
  and Dashboard screens fade in, the chart bars grow, Quick Settings slides in from the right and the
  on-screen keyboard rises from the bottom.
- **System monitor** (bottom bar, with "Resource monitor" from Launcher Config): CPU, RAM and the
  free space on the games folder's disk, each with a bar that turns yellow above 75% and red above
  90%. Narrow screens keep only CPU. The same readings (through sysinfo) feed the desktop top bar,
  so it works on Windows too.
- **Search (Y)**: the on-screen keyboard (A types, X deletes, Y adds a space, B closes) or a
  physical keyboard; filters the current tab by title, source and tags. B on the library clears the
  search.
- **Quick settings (View / Select)**: volume, brightness, mute, night light, FPS, global MangoHud /
  GameMode, sounds; Wi-Fi and Bluetooth; dependency check and library reload; themes; Sleep /
  Restart / Shut down (restart and shut down need a second press). Interface toggles and the theme
  apply only while the app runs (the app settings are only read).
- **Epic and GOG installs** from "Not installed" → Install, with progress on the card and the
  button; they can be cancelled from the options (X). The folder is "Games folder" from the app
  settings, otherwise the default. Steam games install through the Steam client.
- Covers can also be local files (paths, `file://`, `asset://`) or `data:` URLs.

## Controls

| Keyboard | Controller | |
|---|---|---|
| Arrows | D-pad, left stick | navigate (hold to repeat) |
| Enter / Space | A | launch the game, enter a system / "Not installed", choose in menus |
| A | X | game options |
| Q / E | LB / RB | previous / next tab |
| D | R3 | Dashboard |
| Esc / Backspace | B | back; from the library, back to the desktop |
| S or / | Y | search (a physical keyboard types directly) |
| W | View / Select | quick settings (LB / RB or left / right: tab) |
| | Start | back to the desktop |

The glyphs at the bottom show the keys or controller buttons of the last device you used. The mouse
works too: one click selects a card, a second click launches it. While a game runs, the window
minimises and comes back when the game closes.

## Size

The release binary is ~22 MB (fonts and translations included), compared with the Tauri app's
AppImage with WebKitGTK (the comparison is on the website, in the NexusDeck 2 section).

Artwork is downloaded from Steam's CDN and cached in `~/.cache/nexusdeck-bp-proto`.
