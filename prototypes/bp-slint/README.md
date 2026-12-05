# Big Picture în Slint (prototip)

Un test pentru NexusDeck 2.0: Big Picture desenat nativ (Slint, OpenGL), fără WebView, peste
aceeași logică ca aplicația (`crates/nexusdeck-core`). Nu face parte din build-ul aplicației.

Folosește biblioteca reală (`~/.config/nexusdeck/games.json`) și pornește jocurile exact ca
aplicația: Steam, Proton / Wine, Epic, GOG, emulatoare, cu hook-uri, Gamescope și MangoHud.
După fiecare sesiune salvează timpul de joc și ultima rulare în `games.json` (fișierul e citit
din nou înainte de scriere, ca să nu se piardă schimbările făcute între timp de aplicație).
Istoricul din Steam completează rândul „Continue” (doar în memorie).

## Aspectul: aceeași temă, aceleași fonturi, aceeași limbă

- **Tema** aleasă în aplicație (preseturile și temele proprii din Theme Studio) e citită din
  setările aplicației (localStorage-ul WebView-ului, în `~/.local/share/com.andrei.nexus-deck`).
  Fără aplicație instalată se folosește Nexus Dark.
- **Fonturile** sunt cele din aplicație: Chakra Petch pentru titluri, file și logo, IBM Plex Sans
  pentru text (`ui/fonts`, licența OFL alături).
- **Textele** sunt cele din aplicație (`ui/i18n.json`, generat din `src/i18n.js`), în limba aleasă
  acolo (engleză sau română). După ce schimbi textele din aplicație:
  `node prototypes/bp-slint/tools/gen-i18n.mjs`.
- **Iconițele** sunt cele Lucide din aplicație (`ui/icons`).
- **Glifele** din bara de jos urmează controller-ul: Xbox (A B X Y), PlayStation (✕ ○ □ △),
  Nintendo.

## Rulare

```
cd prototypes/bp-slint
cargo run --release                           # ecran complet
cargo run --release -- --windowed
cargo run --release -- --theme emerald-matrix --lang ro
```

`--theme` primește ID-ul unui preset (`nexus-default`, `cyber-crimson`, `emerald-matrix`,
`nordic-frost`, `daylight-clean`, `sakura-blossom`, `mint-breeze`), `--lang` e `en` sau `ro`.
Prima compilare durează câteva minute. Binarul final e în `target/release/nexusdeck-bp-slint`.

## Ce face (ca Big Picture-ul din aplicație)

- **File**: Installed, Favorites, Steam, Epic, GOG, Emulation.
  - Installed are rândurile Continue / Favorites / All games.
  - Steam / Epic / GOG au două niveluri: jocurile instalate plus cardul „Not installed” (un
    mozaic cu coperțile), iar în el jocurile neinstalate. B te întoarce.
  - Emulation are întâi sistemele (PS2, SNES...), apoi jocurile sistemului ales.
- **Eroul**: sursa sau sistemul și emulatorul, timpul de joc, ultima rulare, ProtonDB, runner-ul,
  argumentele; butonul Play / Install / Open; fundalul estompat al jocului selectat.
- **Opțiunile jocului (X)**: Play / Install / Stop, Favorite, Manage (Hide, Browse local files,
  Last launch log, Uninstall, Remove from library), Properties, Cancel. Uninstall și Remove
  cer a doua apăsare.
- **Properties**: runner-ul Wine / Proton, GameMode, MangoHud, DXVK, VKD3D, Esync, Fsync, FSR,
  BattlEye, Easy Anti-Cheat; pentru jocurile emulate emulatorul și core-ul RetroArch.
- **Jurnalul ultimei lansări**, derulat cu D-pad-ul (LB / RB: o pagină).
- **Bara de sus**: rețeaua, bateria dispozitivului (laptop / Steam Deck), bateria controller-ului,
  ceasul.
- **Căutarea (Y)**: tastatura virtuală (A scrie, X șterge, Y spațiu, B închide) sau tastatura
  fizică; filtrează fila curentă după titlu, sursă și etichete. B pe bibliotecă șterge căutarea.
- **Setările rapide (View / Select)**: volum, luminozitate, mut, lumină nocturnă, FPS,
  MangoHud / GameMode global, sunete; Wi-Fi și Bluetooth; verificarea dependențelor și
  reîncărcarea bibliotecii; temele; Sleep / Repornire / Oprire (repornirea și oprirea cer a doua
  apăsare). Comutatoarele interfeței și tema se aplică doar cât rulează prototipul (setările
  aplicației sunt doar citite).
- **Instalarea Epic și GOG** din „Neinstalate” → Instalează, cu progresul pe card și pe buton;
  din opțiuni (X) se poate anula. Folderul e „Folderul jocurilor” din setările aplicației, altfel
  cel implicit. Steam se instalează prin clientul Steam.
- Coperțile pot fi și fișiere locale (căi, `file://`, `asset://`) sau `data:`.

## Comenzi

| Tastatură | Controller | |
|---|---|---|
| Săgeți / WASD | D-pad, stick stâng | navigare (ține apăsat pentru repetare) |
| Enter / Space | A | pornește jocul, intră în sistem / „Not installed”, alege în meniuri |
| X | X | opțiunile jocului |
| Q / E | LB / RB | fila anterioară / următoare |
| Esc / Backspace | B | înapoi / ieșire |
| Y sau / | Y | căutare (tastatura fizică scrie direct) |
| Tab | View / Select | setări rapide (LB / RB sau stânga / dreapta: fila) |
| | Start | ieșire |

Mouse-ul merge și el: un click selectează cardul, al doilea îl pornește.
Cât rulează un joc, fereastra se minimizează și revine când jocul se închide.

## Ce urmărim

- **FPS** (dreapta sus): cadrele desenate pe secundă în timpul animațiilor. Pe un monitor de
  144 Hz ar trebui să fie ~144. În repaus nu se desenează nimic.
- **Dimensiunea**: binarul release are ~22 MB (cu fonturile și traducerile incluse), față de
  AppImage-ul cu WebKitGTK.

Artwork-ul se descarcă de pe CDN-ul Steam și se ține în `~/.cache/nexusdeck-bp-proto`.
