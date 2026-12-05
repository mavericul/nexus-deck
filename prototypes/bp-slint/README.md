# Big Picture în Slint (prototip)

Un test pentru NexusDeck 2.0: Big Picture desenat nativ (Slint, OpenGL), fără WebView, peste
aceeași logică ca aplicația (`crates/nexusdeck-core`). Nu face parte din build-ul aplicației.

Folosește biblioteca reală (`~/.config/nexusdeck/games.json`) și pornește jocurile exact ca
aplicația: Steam, Proton / Wine, Epic, GOG, emulatoare, cu hook-uri, Gamescope și MangoHud.
După fiecare sesiune salvează timpul de joc și ultima rulare în `games.json` (fișierul e citit
din nou înainte de scriere, ca să nu se piardă schimbările făcute între timp de aplicație).
Istoricul din Steam completează rândul „Continue” (doar în memorie).

## Rulare

```
cd prototypes/bp-slint
cargo run --release              # ecran complet
cargo run --release -- --windowed
```

Prima compilare durează câteva minute. Binarul final e în `target/release/nexusdeck-bp-slint`.

## Comenzi

| Tastatură | Controller | |
|---|---|---|
| Săgeți / WASD | D-pad, stick stâng | navigare (ține apăsat pentru repetare) |
| Enter / Space | A | pornește jocul selectat |
| X | X | oprește jocul selectat (dacă a fost pornit de aici) |
| Esc | B | ieșire |

Cât rulează un joc, fereastra se minimizează și revine când jocul se închide.

## Ce urmărim

- **FPS** (dreapta sus): cadrele desenate pe secundă în timpul animațiilor. Pe un monitor de
  144 Hz ar trebui să fie ~144. În repaus nu se desenează nimic („idle”).
- **Dimensiunea**: binarul release are ~16 MB, față de AppImage-ul cu WebKitGTK.
- **Aspectul**: fundalul estompat, cardul selectat (ridicat, cu glow), derularea rândurilor.

Artwork-ul se descarcă de pe CDN-ul Steam și se ține în `~/.cache/nexusdeck-bp-proto`.
