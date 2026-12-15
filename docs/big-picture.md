# Big Picture mode

Big Picture (called **NexusTV** on screen) is a fullscreen interface for playing on a TV or a handheld with
a controller. The keyboard works too.

## Entering and leaving

- **Enter**: the **Big Picture** button in the top bar, or the **Start / Menu** button on the controller.
  To always start in Big Picture, turn on **Start in Big Picture Mode** in
  [Launcher Config](customization.md#launcher-configuration), or start NexusDeck with `--bp`.
- **Leave**: **Exit to Desktop (ESC)** at the top right, **Start / Menu** on the controller, **B** (or
  **Escape** / **Backspace**) on the main screen, or **Exit to Desktop Mode** in the quick settings'
  **Power** tab.

## Controls

| Controller | Keyboard | Action |
|---|---|---|
| D-pad / left stick | Arrow keys (Page Up / Page Down jump 10) | Move |
| **A** | Enter / Space | Launch the game, open a system or a section, confirm |
| **B** | Escape / Backspace | Back: close a menu, clear the search, go back one level, leave Big Picture |
| **X** | A | Game options |
| **Y** | S or / | Search (on-screen keyboard) |
| **LB / RB** | Q / E | Previous / next tab |
| **View / Select** | W | Quick settings |
| **Start / Menu** | — | Leave Big Picture (or close the keyboard or quick settings) |

The hints at the bottom of the screen and in every menu show the buttons of the controller you're using:

| Controller | Bottom | Right | Left | Top | Select |
|---|---|---|---|---|---|
| Xbox and others | A | B | X | Y | VIEW |
| PlayStation | ✕ | ○ | □ | △ | CREATE / SHARE |
| Nintendo Switch | B | A | Y | X | − |

Actions follow the **position** of the button, as in Steam: the bottom button confirms and the right one
goes back, on every controller.

## The main screen

At the top: the tabs, search, Wi-Fi / Ethernet status, battery, controller battery, clock, **Settings** and
**Exit**. In the middle: the selected game (title, source or emulator, playtime, and chips with when you last
played it, its ProtonDB rating and runner) with its main button: **Play**, **Install**, **Installing %** or
**Playing**. Its artwork fills the background and fades into the next game's as you move. Below: the games.

The controller battery is shown while a wireless controller is connected and reports its level: on Linux,
controllers the kernel exposes as a battery (Xbox through xpadneo, DualSense, DualShock and others), on
Windows, Xbox controllers.

### Tabs

| Tab | Contents |
|---|---|
| **Installed** | All installed games from every source, starting with **Continue** |
| **Favorites** | Your favorites |
| **Stores** | Three levels: Steam, Epic and GOG, then a store's installed games, then the rest of its library |
| **Sideloaded** | Games that don't come from a store: Linux Native, Lutris, and Windows games you added yourself (Wine / Proton) |
| **Emulation** | Two levels: systems, then their games |

### Continue

The **Installed** tab is split into rows: **Continue** (the 5 games you played most recently, from any
source), **Favorites**, then **All games** in alphabetical order. **Left / Right** move within a row,
**Up / Down** move between rows. A game can appear in more than one row. The game you played last is
selected when you enter Big Picture. **Continue** includes the games you launched from NexusDeck and, for
Steam games, the last played date Steam keeps, so games you started from Steam itself show up too.

### Stores

The carousel first shows one card per store that has games (**Steam**, **Epic Games**, **GOG**), with how
many of its games are installed and your total playtime. **A** opens a store: its installed games,
followed by a **Not installed** card with the number of games you own but haven't installed. Open that card
with **A** to browse those games, and install one from its options. **B** goes back one level at a time
(*Stores › Steam › Not installed*). When an installation finishes, the game moves to the installed games by
itself.

### Sideloaded

Games that don't come from a store, in one row per kind when there are several: **Linux Native**,
**Lutris**, and **Windows (Wine / Proton)** for Windows games you added yourself.

### Emulation

The carousel first shows one card per system that has games. **A** opens a system and shows its games;
**B** goes back to the systems. A line above the title shows where you are (*Emulation › PlayStation*).
See [Emulation](emulation.md#quitting-a-game-with-the-controller) for quitting a game with the controller.

## Search

**Y** opens the on-screen keyboard:

| Button | Action |
|---|---|
| D-pad | Move between keys |
| **A** | Type the selected key |
| **X** | Backspace |
| **Y** | Space |
| **B** / Start | Close the keyboard |

The library is filtered as you type. In the Stores tab, search looks through all
the games of every store (or of the store you opened), installed or not. **B** on the main screen clears the search.

## Game options

**X** on a game opens its options:

- **Play** or **Install**
- **Update game**, for Epic games with an update available
- **Add to / Remove from Favorites**
- **Manage**:
  - **Hide this game** / **Unhide this game**
  - **Browse local files**
  - **Last launch log**: scroll with the D-pad (LB / RB jump a page), **A** copies the log, **B** closes it
  - **Uninstall** (not for emulated games)
  - **Remove from library**
- **Properties...**
- **Cancel**

**Uninstall** and **Remove from library** need a second press to confirm, so one wrong press can't
delete a game.

### Properties

Per-game settings, changed with the controller. **Left / Right** changes a value, **A** toggles or applies,
**B** goes back without saving, **Save Changes** saves.

- **Windows games on Linux**: runner, GameMode, MangoHud, DXVK, vkd3d-proton, Esync, Fsync, FSR,
  BattlEye, Easy Anti-Cheat, launch arguments.
- **Emulated games**: emulator, RetroArch core, GameMode, MangoHud.
- **On Windows**: launch arguments.

## Quick settings

**View / Select**, or the **Settings** button, opens the quick settings panel. **Up / Down** move through
the items, **Left / Right** adjust sliders or switch tabs, **LB / RB** switch tabs, **A** activates an item
and **B** closes the panel.

| Tab | Items |
|---|---|
| **Quick Access** | Screen brightness, master volume, mute, night light, FPS overlay, navigation sounds, global MangoHud, global GameMode |
| **Network & BT** | Wi-Fi on/off (shows the network name), Bluetooth on/off (Linux) |
| **System** | Check for updates / Download & Restart, check dependencies, reload the interface |
| **Theme** | Switch between preset and custom themes |
| **Power** | Exit Big Picture, restart NexusDeck, quit, sleep, restart the system, shut down |

Restarting and shutting down the system ask for confirmation. On Windows, the brightness, volume, Wi-Fi,
Bluetooth and dependency items are hidden.

- **Night light** tints the screen to reduce blue light.
- **FPS overlay** shows how fast the interface is drawn.
- **Navigation sounds** are the soft clicks played when you move, switch tabs, select or go back. On by default.
- **Global MangoHud / GameMode** are master switches: when off, no game starts with MangoHud or GameMode,
  whatever its own setting. They are the same switches as in **Launcher Config → Performance**.
