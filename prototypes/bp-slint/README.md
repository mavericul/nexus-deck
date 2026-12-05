# NexusDeck în Slint (prototip)

Un test pentru NexusDeck 2.0: interfața desenată nativ (Slint, OpenGL), fără WebView, peste
aceeași logică ca aplicația (`crates/nexusdeck-core`). Nu face parte din build-ul aplicației.
Are vederea desktop (biblioteca și pagina jocului) și Big Picture, în aceeași fereastră, ca în
aplicație.

Folosește biblioteca reală (`~/.config/nexusdeck/games.json`) și pornește jocurile exact ca
aplicația: Steam, Proton / Wine, Epic, GOG, emulatoare, cu hook-uri, Gamescope și MangoHud.
După fiecare sesiune salvează timpul de joc și ultima rulare în `games.json` (fișierul e citit
din nou înainte de scriere, ca să nu se piardă schimbările făcute între timp de aplicație).
Istoricul din Steam completează rândul „Continue” (doar în memorie).

## Aspectul: aceeași temă, aceleași fonturi, aceeași limbă

- **Tema** aleasă în aplicație (preseturile și temele proprii din Theme Studio) e citită din
  setările aplicației (localStorage-ul WebView-ului, în `~/.local/share/com.andrei.nexus-deck`).
  Fără aplicație instalată se folosește Nexus Dark.
- **Fonturile** sunt cele din aplicație: Chakra Petch pentru titluri, file și logo, Manrope pentru
  text (`ui/fonts`, licența OFL alături).
- **Textele** sunt cele din aplicație (`ui/i18n.json`, generat din `src/i18n.js`), în limba aleasă
  acolo (engleză sau română). După ce schimbi textele din aplicație:
  `node prototypes/bp-slint/tools/gen-i18n.mjs`.
- **Iconițele** sunt cele Lucide din aplicație (`ui/icons`).
- **Glifele** din bara de jos urmează controller-ul: Xbox (A B X Y), PlayStation (✕ ○ □ △),
  Nintendo.

## Rulare

```
cd prototypes/bp-slint
cargo run --release                           # vederea desktop, în fereastră
cargo run --release -- --bp                   # direct în Big Picture (ecran complet)
cargo run --release -- --bp --windowed        # Big Picture în fereastră
cargo run --release -- --theme emerald-matrix --lang ro
```

`--theme` primește ID-ul unui preset (`nexus-default`, `cyber-crimson`, `emerald-matrix`,
`nordic-frost`, `daylight-clean`, `sakura-blossom`, `mint-breeze`), `--lang` e `en` sau `ro`.
Prima compilare durează câteva minute. Binarul final e în `target/release/nexusdeck-bp-slint`.

## Vederea desktop

- **Aspectul**: culorile și pattern-ul de fundal ale temei (grid, puncte, diagonale, iconițe
  etc., ca în Theme Centre), tab-urile din bara laterală și butoanele colorate după accentul temei.
- **Bara de sus**: versiunea aplicației și logo-ul (deschid „Despre NexusDeck”, cu informațiile
  despre sistem), meniul Add Game, căutarea (filtrează după titlu, Ctrl+F, Esc o șterge),
  CPU / RAM, butonul Big Picture.
- **Bara laterală**: Installed / Favorites / Hidden cu numărul de jocuri, sursele (Steam, Epic,
  GOG, Lutris, Emulation), colecțiile (etichetele), descărcarea în curs.
- **Biblioteca**: grilă sau listă, sortare (nume, sursă, ultima rulare, timp de joc), „Continue
  playing” pe Installed, secțiuni ca în aplicație (instalate / neinstalate la magazine, câte una
  pe sistem la Emulare). Coperțile jocurilor neinstalate sunt gri și își recapătă culoarea la
  hover. Pe card: Play / Stop / Install, steaua de favorit, starea (rulează, se instalează).
  Coperțile se încarcă doar când cardul ajunge pe ecran.
- **Meniul contextual** (click dreapta pe un joc sau „…” pe pagina lui): pornește jocul,
  folderul jocului, jurnalul ultimei lansări (cu Copiază / Deschide fișierul), un .exe în prefix,
  Wine Tools (Winetricks, Task Manager, Control Panel, registry, winecfg, consola, Bash),
  scurtătura pe desktop, Adaugă în Steam, favorit, ascunde / arată, eliminarea din bibliotecă
  (cu dezinstalarea opțională a fișierelor).
- **Pagina jocului** (click pe card): bannerul, Play / Stop / Install, folderul jocului, sursa,
  ProtonDB, runner-ul, GameMode / MangoHud, etichetele; ultimele 7 / 30 de zile, timpul de joc,
  sesiunile, graficul pe zile; „Despre joc” de pe Steam / PCGamingWiki (ținut minte 30 de zile);
  backup-urile salvărilor, cu Creează și Restaurează (restaurarea cere a doua apăsare). Esc sau
  „Bibliotecă” te întorc.
- Încă doar în aplicație (un toast spune asta): setările jocului, colecțiile, coperta automată,
  actualizarea Epic, fereastra Add Game și instalatorul, scanarea ROM-urilor, Theme Centre,
  Dashboard, Runner / Emulator Manager, Launcher Config, conectarea la magazine.

## Big Picture (ca în aplicație)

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
| Esc / Backspace | B | înapoi; din bibliotecă, înapoi la desktop |
| Y sau / | Y | căutare (tastatura fizică scrie direct) |
| Tab | View / Select | setări rapide (LB / RB sau stânga / dreapta: fila) |
| | Start | înapoi la desktop |

Mouse-ul merge și el: un click selectează cardul, al doilea îl pornește.
Cât rulează un joc, fereastra se minimizează și revine când jocul se închide.

## Ce urmărim

- **FPS** (dreapta sus): cadrele desenate pe secundă în timpul animațiilor. Pe un monitor de
  144 Hz ar trebui să fie ~144. În repaus nu se desenează nimic.
- **Dimensiunea**: binarul release are ~22 MB (cu fonturile și traducerile incluse), față de
  AppImage-ul cu WebKitGTK.

Artwork-ul se descarcă de pe CDN-ul Steam și se ține în `~/.cache/nexusdeck-bp-proto`.
