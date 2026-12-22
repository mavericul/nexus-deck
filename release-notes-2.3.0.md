# NexusDeck 2.3.0

Four new stores, library filters, Winetricks per game, checks before a game starts, and system notifications.

## New stores

- **itch.io**: connect with an API key from your itch.io account. Every game you bought or claimed shows up in your library. NexusDeck installs the native Linux build when there is one, otherwise the Windows build with its own prefix and runner.
- **Amazon Games / Prime Gaming**: works through [nile](https://github.com/imLinguin/nile), the same tool Heroic uses. If Heroic is installed, NexusDeck finds nile automatically.
  - Sign in through your browser, then install, launch and uninstall from NexusDeck.
  - Games already installed with nile or Heroic are picked up when you resync.
- **EA app and Ubisoft Connect**: these use the official apps, the same way Heroic and Lutris do.
  - On Linux, **Setup** installs the app in its own Wine/Proton prefix, using GE-Proton if you have it.
  - You sign in and install games in the official app; NexusDeck adds them to your library and launches them.
  - On Windows, **Scan** finds games already installed by the official apps.
  - Only installed games appear, and downloads happen in the official app. See [the docs](https://github.com/mavericul/nexus-deck/blob/main/docs/ea-ubisoft.md) for details.

## Library

- **Filters**: narrow the library by type (Windows, Linux native, Steam, emulated), ProtonDB rating, genre and activity (recently played, not played for a while, never played). Options in the same group match any of them; different groups must all match.
- **Store logos**: the sidebar and Big Picture now use each store's real logo, tinted with the store's color.
- **Stores section**: all stores are grouped in a **Stores** section in the sidebar that you can collapse. NexusDeck remembers whether it is open or closed.
- **Sideloaded**: "Lutris / Wine" is now **Sideloaded**, like the Big Picture tab, and it also lists the Windows games you added yourself.

## Games

- **Winetricks per game**: install common Windows components (Visual C++ runtimes, .NET, DirectX, fonts, PhysX and more) or any Winetricks verb from the game's **Advanced** settings. Components already installed in the prefix are marked.
- **Checks before launch**: if the game's executable or its chosen Wine/Proton runner is missing, NexusDeck tells you why the game can't start instead of failing silently. It also warns when less than 1 GB is free on the game's disk.

## Notifications

- **System notifications**: you get a desktop notification when a download or installation finishes or fails, and when a new NexusDeck version is available.

## Notes

- The itch.io key is stored only on your computer (`~/.config/nexusdeck/itch.json`, readable only by your user).
- Ubisoft Connect can stay open after you quit a game, so NexusDeck keeps showing the game as running until you close it.
- Uninstall EA and Ubisoft games from their official app, then resync.
