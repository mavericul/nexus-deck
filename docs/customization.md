# Customization

## Theme Centre

Open it with **Theme Centre** in the top bar. It has two tabs.

### Theme gallery

- **Preset themes**: click one to apply it.
- **Custom themes**: the themes you saved. **Customize in Studio** edits one, **Delete theme** removes it.
- **Import .json** / **Export .json**: share themes as files. Exported themes include the background
  pattern and the pattern icons.

In Big Picture, switch themes from **Settings → Theme**.

### Studio

Build your own theme, with a live preview:

| Setting | |
|---|---|
| **Base Contrast** | Dark or light mode |
| **Main Background** | The app's background |
| **Panels & Sidebar** | Panels, sidebar and cards |
| **Accent & Buttons** | The main accent color |
| **Secondary Highlight** | The second accent color |
| **Card Hover Glow** | The glow around hovered and selected cards |
| **Logo Gradient** | The three colors of the logo |
| **Background Pattern** | None, Dots, Grid, Diagonal, Crosshatch, Scanlines, Carbon or Tech Plus |
| **Pattern icons** | Up to 3 [Lucide](https://lucide.dev) icons repeated as a grid in the background. Pick them from the suggestions, browse all icons by category, or search by name or tag. |

Give the theme a name and **Save theme**. **Reset Theme** returns to the default.

## Launcher configuration

Open **Management → Launcher Config** in the sidebar.

### General

| Option | |
|---|---|
| **Start in Big Picture Mode** | NexusDeck opens directly in [Big Picture](big-picture.md). |
| **Minimize on Game Launch** | The window minimizes when a game starts and comes back when the last running game closes. On by default. |
| **Discord Rich Presence** | Shows the game you're playing, and for how long, on your Discord profile. Discord must be running on the same computer. |
| **Close Window Keeps App Running** | Closing the window hides NexusDeck in the system tray instead of quitting. |
| **Start in Background** | NexusDeck starts hidden in the system tray. |
| **Download Speed Limit** | In MB/s; empty or 0 means unlimited. Applies to GOG and GE-Proton downloads, and can be changed during a download. Epic downloads (made by legendary) aren't limited. |
| **System Notifications** | When NexusDeck isn't the active window, a system notification tells you that a download or install finished (or failed), a GE-Proton download is ready, or a new NexusDeck version is out. On Linux it goes through your desktop's notification service; on Windows it's a toast. |
| **Notify About New GE-Proton Versions** | Shows a card when a new GE-Proton is released (Linux). See [Runners](runners.md#new-ge-proton-notification). |
| **Library & Settings** | **Export** saves your library (with play time and sessions), emulation setup, tray and interface settings to one `.json` file. **Import** replaces them with the ones from such a file, then restarts NexusDeck. See [Moving to another PC](#moving-to-another-pc). |
| **System Language** | English, Deutsch, Español, Français, Italiano, Polski, Português, Română and Українська. |
| **Application Updates** | Check for and install NexusDeck updates. See [Getting started](getting-started.md#updating-nexusdeck). |
| **System Dependencies Wizard** | Check and install Wine, Winetricks, GameMode, MangoHud and legendary (Linux). See [Getting started](getting-started.md#dependency-wizard). |

### Performance

Linux only; the tab is hidden on Windows.

| Option | |
|---|---|
| **Enable Feral GameMode Globally** | Master switch: when off, no game starts with GameMode, whatever its own setting. When on, each game's setting applies. The same switch as **Global Feral GameMode** in Big Picture's quick settings. |
| **Enable MangoHud Overlay Globally** | The same, for MangoHud. |
| **VKD3D / DXVK Async Pipeline Shader Compiling** | When enabled (default), NexusDeck sets `DXVK_ASYNC=1` for Windows games on Linux, so shaders compile in the background and cause less stutter. It works with DXVK builds that support it (dxvk-async / dxvk-gplasync); other builds ignore the variable. A game's own `DXVK_ASYNC` variable takes priority. |

### Paths & Libraries

| Option | |
|---|---|
| **Default Games Installation Directory** | The folder suggested when you install an Epic game. Empty means legendary's default. |
| **Save Backups Folder** | Where [save backups](backups.md#where-backups-are-stored) are kept. Choosing a folder moves your existing backups into it (**Browse**); **Default** goes back to the default folder. Useful with a folder synced by Nextcloud or Syncthing. |
| **Default Wine Prefix Directory** | Linux only. Where new prefixes are created: by the setup installer (`<folder>/<game>`) and for Epic installs (`<folder>/Epic/<game>`). Empty means `~/Games/Prefixes`. Existing games keep their prefix. |

### Interface

| Option | |
|---|---|
| **Performance Mode** | Turns off blur, translucent panels, glow and animations. Turn it on if the interface feels slow. |
| **Top Bar Resource Monitor** | CPU and RAM usage in the top bar. |
| **Font** | The text font: Manrope (default), Inter, Plus Jakarta Sans, DM Sans, Outfit, Nunito or your system font. Headings keep Chakra Petch. |
| **Font Size** | Small, Medium (default), Large, Extra Large. |
| **Interface Scaling** | Zoom the whole interface. |

### Moving to another PC

**Export** in **Launcher Config → General** creates `nexusdeck-backup-<date>.json` with:

- your library: every game, its settings, play time and play sessions;
- emulation setup (emulators and ROM folders);
- system tray settings;
- interface settings: theme and custom themes, language, layout, default runner, Big Picture settings.

It doesn't contain your Epic or GOG logins (sign in again on the new PC), the games themselves, Wine prefixes
or save backups. Paths are kept as they are, so games installed in another folder on the new PC need their
paths changed.

**Import** shows what the file contains and asks for confirmation. Your current files are first copied to
`~/.config/nexusdeck/pre-import-<time>/` (`%APPDATA%\nexusdeck\` on Windows), so you can go back by copying
them over. NexusDeck then restarts.

## System tray

With the tray enabled, NexusDeck's tray icon offers:

- **Open NexusDeck**
- **Quick Launch**: your 6 most played installed games, to start them without opening the window
- **Quit NexusDeck**

## Language

NexusDeck is available in **English**, **Deutsch**, **Español**, **Français**, **Italiano**, **Polski**,
**Português**, **Română** and **Українська**. Change it in **Launcher Config → General → System
Language**. The change applies immediately, including in Big Picture.

Messages that come from the game engine itself (install errors and progress) are shown in Romanian when
the interface is in Romanian and in English for every other language.
