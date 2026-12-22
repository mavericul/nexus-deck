# itch.io

NexusDeck shows the games you bought or claimed on itch.io, installs them straight from itch.io and runs
them natively on Linux or through Wine/Proton.

## Connecting

1. Click the itch.io tile in the sidebar's Stores section (it shows a key until you log in).
2. **Open itch.io API keys** opens your account's API keys page in the browser. Click
   **Generate new API key** and copy the key.
3. Paste the key into the box and click **Authenticate & Fetch Library**.

Every game and tool in your purchases appears in the library with its cover; soundtracks, books and
other non-game items are skipped. The key is kept in `~/.config/nexusdeck/itch.json`, readable only by
your user, and is never sent anywhere but `api.itch.io`.

The **Login** button, or right-click on itch.io → **Resync Library**, refreshes the library.
**Disconnect & Remove** removes itch.io games from the library and deletes the saved key. You can also
revoke the key at any time on the same itch.io page.

## Installing

Click **Install** on an itch.io game. NexusDeck:

1. picks the right download: on Linux the native Linux build when the game has one, otherwise the
   Windows build (64-bit is preferred, demos and preorders are skipped);
2. downloads it with progress in the sidebar download panel (the queue and speed limit apply);
3. unpacks it (`.zip`, `.tar.*` built in; `.7z` and `.rar` need `7z` or `bsdtar`) into
   `~/Games/itch/<title>`, or the games folder chosen in **Launcher Config**;
4. finds the game's executable. Windows builds on Linux get their own prefix at
   `~/Games/Prefixes/itch/<game id>` and the best runner you have (GE-Proton first).

If the executable can't be found (some games ship several), pick it in the game's settings.

## Uninstalling

**Uninstall** deletes the game's folder and its NexusDeck prefix. Only folders that NexusDeck
installed itself (they contain a `.nexusdeck-itch.json` marker) are deleted.
