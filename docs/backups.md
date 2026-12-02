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

The folder is remembered for the game.

## Creating a backup

Optionally write a note (for example *Before boss fight*) and click **Create Backup**. The backup appears in
the list below, with its date, size, number of files and note.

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

`~/.config/nexusdeck/backups/<game>/` on Linux, `%APPDATA%\nexusdeck\backups\<game>\` on Windows. Each
backup is a `.zip` archive, so you can also open or copy them yourself.

For cloud saves of Epic games, see [Epic Games](epic-games.md#cloud-saves).
