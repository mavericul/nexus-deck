# Save backups

NexusDeck can back up a game's save folder into compressed archives and restore them later. Backups are
useful before a risky update, a hard boss, or before trying mods.

The **Save Backups** section is in each game's [settings](game-settings.md) (it appears once the game is
in your library).

## Choosing the save folder

- **Browse**: pick the folder that holds the game's saves.
- **Auto-Detect**: NexusDeck looks for save folders inside the game's Wine/Proton prefix or Steam
  `compatdata`: `Documents`, `Saved Games`, `AppData/Local`, `AppData/LocalLow`, `AppData/Roaming`.
  Shared folders such as `My Games` or your home folder are never chosen as a whole, so a restore can't
  overwrite other games' saves.

For **emulated games**, Auto-Detect finds the save folder of the emulator that runs the game: RetroArch's
`saves`, the DuckStation and PCSX2 memory cards, PPSSPP's `SAVEDATA`, Dolphin's GameCube or Wii saves, and
the save folders of Cemu, Ryujinx and RPCS3, for native, Flatpak, Windows and portable installs. This folder
is shared by all the games of that emulator, so a backup holds all of them, and a restore brings all of
them back to that moment. (melonDS, xemu and Xenia keep saves next to the ROM or in a disk image and aren't
detected.)

The folder is remembered for the game.

## Creating a backup

Optionally write a note (for example *Before boss fight*) and click **Create Backup**. The backup appears in
the list below, with its date, size, number of files and note.

## Automatic backups before each launch

Turn on **Back up saves automatically before each launch** (under the save folder) and NexusDeck backs up
the save folder every time you start the game, before the game runs. These backups are labeled **Auto Backup
(Before Launch)** and NexusDeck keeps the **last 3**; older ones are deleted. If the save folder is empty or
doesn't exist yet (the first time you play), nothing is backed up. If a backup fails, you get a notification
and the game starts anyway.

## Restoring

**Restore** asks for confirmation, then:

1. makes an **Auto Snapshot (Pre-Restore)** of your current saves, so a restore can always be undone;
2. writes the backup's files into the save folder.

The restore is done carefully: each file is first written to a temporary file and moved into place only
once it is complete, so an interrupted restore never leaves half-written saves, and archive entries that
would write outside the save folder are refused.

NexusDeck keeps the **5 most recent automatic snapshots** per game and deletes older ones. Your manual
backups are never deleted automatically.

## Deleting

**Delete** removes a backup archive permanently, after confirmation.

## Where backups are stored

By default `~/.config/nexusdeck/backups/<game>/` on Linux, `%APPDATA%\nexusdeck\backups\<game>\` on
Windows. Each backup is a `.zip` archive, so you can also open or copy them yourself.

To keep them somewhere else, for example in a folder synced by Nextcloud, Syncthing or Dropbox, choose
**Save Backups Folder** in [Launcher Config → Paths & Libraries](customization.md#paths--libraries).
NexusDeck moves your existing backups there; if some can't be moved, they stay in the old folder and a message
says how many. **Default** goes back to the default folder, moving them back the same way.

Backups that appear in the folder on their own (copied from another PC, or synced) are picked up the next
time you open a game's backups.

For cloud saves of Epic games, see [Epic Games](epic-games.md#cloud-saves).
