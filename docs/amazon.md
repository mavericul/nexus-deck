# Amazon Games (Prime Gaming)

NexusDeck shows your Amazon Games library, including games claimed with Prime Gaming, installs and
uninstalls them, and launches them through Wine/Proton. It uses
[nile](https://github.com/imLinguin/nile), the same open-source tool Heroic uses for Amazon.

## Installing nile

NexusDeck looks for `nile` in your `PATH`, in `~/.local/bin` and inside a Heroic installation, so if you
already have Heroic there's nothing to do. Otherwise download the Linux build from
[nile's releases](https://github.com/imLinguin/nile/releases), make it executable and put it in
`~/.local/bin`:

```bash
chmod +x ~/Downloads/nile
```

```bash
mv ~/Downloads/nile ~/.local/bin/
```

## Logging in

1. Click the Amazon tile in the sidebar's Stores section (it shows a key until you log in).
2. **Open Amazon Login Page** opens Amazon's sign-in page in your browser. Sign in as usual.
3. Amazon then sends you to an amazon.com page. Copy its whole address from the address bar (it contains
   `openid.oa2.authorization_code=`) and paste it into the box.
4. **Authenticate & Fetch Library**.

Your login is kept by nile in `~/.config/nile`. The **Login** button, or right-click on Amazon →
**Resync Library**, refreshes the library. **Disconnect & Remove** removes Amazon games from the library
and logs nile out.

## Installing and playing

Click **Install** on an Amazon game. nile downloads it into `~/Games/Amazon/<title>` (or the games folder
chosen in **Launcher Config**), with progress in the sidebar download panel. NexusDeck then reads the
game's launch command from nile, including the arguments and the `FUEL_*` / `AMAZON_GAMES_*` variables
the game expects, and gives it its own prefix at `~/Games/Prefixes/Amazon/<product id>` with the best
runner you have (GE-Proton first). You can change the runner and everything else in the game's settings.

Games you installed earlier with nile or Heroic are picked up on the next resync.

## Uninstalling

**Uninstall** runs `nile uninstall`, which deletes the game's files, and removes the game's NexusDeck
prefix.
