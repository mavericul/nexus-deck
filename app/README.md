# NexusDeck 2 (Slint)

Aplicația NexusDeck: interfața desenată nativ (Slint, OpenGL), fără WebView, peste logica din
`crates/nexusdeck-core`. Are vederea desktop (biblioteca și pagina jocului) și Big Picture, în
aceeași fereastră. Rulează pe Linux și pe Windows (pe Windows, opțiunile doar pentru Linux, ca
runner-ele, prefixele Wine, GameMode sau MangoHud, sunt ascunse; `NEXUSDECK_WINDOWS_UI=1` arată
interfața de Windows și pe Linux). Aplicația Tauri (1.x) e arhivată în branch-ul `tauri-legacy`.

Folosește biblioteca reală (`~/.config/nexusdeck/games.json`) și pornește jocurile exact ca
aplicația: Steam, Proton / Wine, Epic, GOG, emulatoare, cu hook-uri, Gamescope și MangoHud.
După fiecare sesiune salvează timpul de joc și ultima rulare în `games.json` (fișierul e citit
din nou înainte de scriere, ca să nu se piardă schimbările făcute între timp de aplicație).
Istoricul din Steam completează rândul „Continue” (doar în memorie).

## Setările: `~/.config/nexusdeck/settings.json`

Tema, limba, Launcher Config și setările rapide
sunt în `~/.config/nexusdeck/settings.json` (un obiect JSON, aceleași chei ca în aplicația Tauri:
`nexus_theme_config`, `nexus_language`, `nexusdeck_ui_config`, `nexus_bp_system_state_v1` etc.).
La prima pornire, dacă fișierul nu există, setările sunt importate o singură dată din
localStorage-ul aplicației Tauri 1.x (`~/.local/share/com.andrei.nexus-deck`), care rămâne neatins.
Pentru a reface importul, șterge `settings.json`. Biblioteca (`games.json`) și
`tray_settings.json` sunt aceleași ca în aplicația Tauri. Variabila `NEXUSDECK_SETTINGS` schimbă calea
(pentru teste).

## Aspectul: aceeași temă, aceleași fonturi, aceeași limbă

- **Tema** (preseturile și temele proprii din Theme Studio) e în setările proprii (mai jos).
  Fără setări se folosește Nexus Dark.
- **Fonturile** sunt cele din aplicație: Chakra Petch pentru titluri, file și logo, Manrope pentru
  text (`ui/fonts`, licențele OFL alături). Fontul textului se poate schimba din Launcher Config →
  Interfață (Inter, Plus Jakarta Sans, DM Sans, Outfit, Nunito sau fontul sistemului); titlurile
  rămân Chakra Petch.
- **Textele** sunt în `ui/i18n.json` (engleză și română; o cheie cu sufixul `_win` înlocuiește
  textul pe Windows).
- **Blur-ul**: Slint nu are `backdrop-filter`, așa că la deschiderea unei ferestre
  sau a meniului contextual aplicația face o captură a ferestrei fără stratul nou, o estompează în
  Rust (echivalentul lui `blur(16px)`) și o pune sub overlay (`src/backdrop.rs`). Captura se reface
  când redimensionezi fereastra sau comuți setarea. **Modul Performanță** (Launcher Config →
  Interfață) oprește blur-ul (fundaluri opace), animațiile și umbra glow de pe carduri; cine
  dezactivase Glassmorphism în versiunile vechi îl are pornit automat.
- **Dimensiunea fontului** și **Scalarea interfeței** din Launcher Config se aplică pe loc.
- **Ferestrele** se deschid și se închid cu fade (deschiderea ca în aplicație: scale 0.95 → 1,
  250 ms; închiderea 150 ms). Tux Runner nu se închide la click pe fundal.
- **Tooltip-urile** de pe graficele din Dashboard și de pe pagina jocului („28 nov: 1h 20m”)
  înlocuiesc atributul `title` al aplicației, pe care Slint nu îl are.
- **Iconițele** sunt cele Lucide din aplicație (`ui/icons`).
- **Mesajele din `nexusdeck-core`** (erori, progresul instalărilor) sunt scrise în română; cu
  interfața în engleză sunt traduse după tipar în `src/core_msgs.rs`.
- **Blur-ul** se reface și când se schimbă tema (Theme Centre), fontul, scalarea sau limba.
- **Sunetele de navigare** se aud doar în Big Picture.
- **Glifele** din bara de jos urmează controller-ul: Xbox (A B X Y), PlayStation (✕ ○ □ △),
  Nintendo.

## Rulare

```
cd app
cargo run --release                           # vederea desktop, în fereastră
cargo run --release -- --bp                   # direct în Big Picture (ecran complet)
cargo run --release -- --bp --windowed        # Big Picture în fereastră
cargo run --release -- --theme emerald-matrix --lang ro
cargo run --release -- --launch steam_570          # pornește un joc (ca scurtăturile aplicației)
```

`--theme` primește ID-ul unui preset (`nexus-default`, `cyber-crimson`, `emerald-matrix`,
`nordic-frost`, `daylight-clean`, `sakura-blossom`, `mint-breeze`), `--lang` e `en` sau `ro`.
Prima compilare durează câteva minute. Binarul final e în `target/release/nexusdeck`.
`--background` pornește doar în tray; `--version` afișează versiunea.

## Instalare și pachete

Versiunea e cea din `Cargo.toml` (acum `2.0.6`), afișată și în bara de sus.

- **Local, fără pachet**: `bash app/packaging/install-local.sh` (din rădăcina
  repo-ului) pune binarul în `~/.local/bin`, intrarea din meniu și iconițele în `~/.local/share`.
  `--remove` le șterge.
- **Arch / CachyOS**: `packaging/PKGBUILD` construiește din tag-ul `native-v<versiune>`
  (`makepkg -si`). Pachetul se numește `nexusdeck`.
- **Release pe GitHub**: un tag `native-v2.0.6` pornește `.github/workflows/release-native.yml`:
  testează `nexusdeck-core`; pe Linux construiește arhiva (binar, `.desktop`, iconițe) cu
  PKGBUILD-ul (container Arch) și AppImage-ul (Ubuntu 22.04); pe Windows installer-ul Inno Setup
  (`packaging/windows/nexusdeck.iss`) și varianta portabilă `.zip`. Fiecare fișier are suma
  SHA-256 alături. Rulat manual (fără tag), păstrează build-urile ca artifacte.
- **Windows**: installer-ul pune NexusDeck în `%LOCALAPPDATA%\Programs\NexusDeck` (sau, la
  alegere, pentru toți utilizatorii), cu scurtăturile din Start Menu (și Big Picture) și
  dezinstalarea; actualizarea din aplicație descarcă installer-ul nou, îl verifică și îl rulează
  fără întrebări, apoi NexusDeck repornește. Varianta `.zip` nu se actualizează singură.
- **Intrarea din meniu** (`packaging/nexusdeck.desktop`) are acțiunea „Big Picture”; fereastra are
  app_id-ul `nexusdeck`, deci KDE îi arată iconița în bara de activități.
- **Pornește în fundal** (Launcher Config → General) scrie și
  `~/.config/autostart/nexusdeck.desktop`, ca NexusDeck să pornească în tray la logare;
  dezactivarea îl șterge.
- **Resursele** sunt toate în `app`: iconițele în `assets/icons`, fonturile în `ui/fonts`,
  traducerile în `ui/i18n.json`.

## Vederea desktop

- **Aspectul**: culorile și pattern-ul de fundal ale temei (grid, puncte, diagonale, iconițe
  etc., ca în Theme Centre), tab-urile din bara laterală și butoanele colorate după accentul temei.
- **Bara de sus**: versiunea aplicației și logo-ul (deschid „Despre NexusDeck”, cu informațiile
  despre sistem), meniul Add Game, căutarea (filtrează după titlu, Ctrl+F, Esc o șterge),
  CPU / RAM, butonul Big Picture.
- **Bara laterală**: Installed / Favorites / Hidden cu numărul de jocuri, sursele (Steam, Epic,
  GOG, Lutris, Emulation), colecțiile (etichetele), descărcarea în curs.
- **Emulare**: câte o secțiune pe sistem, iar la final „Sisteme pregătite · fără ROM-uri” (sistemele
  cu emulator instalat, cu folderul lor și „Deschide folderul”, care îl creează dacă lipsește).
  Wine Tools și „Rulează .exe în prefix” nu apar la jocurile emulate.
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
- **Setările jocului** (Configurare din meniu, rotița de pe card / pagină, „Adaugă Joc” pentru un
  joc nou): titlul, executabilul, runner-ul, prefixul, emularea (emulatorul și core-ul RetroArch),
  backup-urile salvărilor (folder, Auto-Detectare, Creează / Restaurează / Șterge, backup automat),
  argumentele, coperta, GameMode / MangoHud, salvările în cloud Epic / GOG și opțiunile avansate:
  DXVK, VKD3D, Esync, Fsync, FSR, BattlEye, EAC, Gamescope, DLL override-uri, variabile de mediu,
  scripturile la lansare, importul / exportul profilului. Confirmările folosesc fereastra
  aplicației (Anulează / Da / Șterge).
- **Etichetele** (meniul contextual → Etichete): câmpul cu virgule și presetările Backlog /
  Completed / Multiplayer / Co-Op; apar la Colecții în bara laterală.
- **Coperta automată** (meniul contextual): SteamGridDB (cu `STEAMGRIDDB_API_KEY`) sau Steam.
- **Actualizările Epic**: la pornire, dacă legendary e instalat, jocurile Epic cu actualizări
  primesc eticheta pe card și „Actualizează” în meniu, cu progresul pe card.
- **Sursele din bara laterală**: Steam / Lutris re-scanează și adaugă jocurile noi; Epic și GOG
  deschid fereastra de conectare (pagina de login, codul / adresa, Autentifică și Sincronizează),
  iar GOG conectat re-sincronizează biblioteca.
- **Instalatorul de .exe** (Adaugă Joc → Instalează Setup .exe): numele, fișierul (Răsfoiește
  completează și numele), runner-ul; la final jocul e adăugat cu prefixul creat și coperta caută.
- **Emulator Manager** (Administrare, „Setup” la Emulare, Adaugă Joc → Scanează folderele de
  ROM-uri): folderul ROM-urilor, crearea folderelor lipsă, emulatoarele (instalarea Flatpak,
  alegerea manuală a executabilului), sistemele (emulatorul ales, core-urile RetroArch, importul
  BIOS-ului) și scanarea ROM-urilor în bibliotecă (cele dispărute sunt marcate neinstalate).
- **Runner Manager**: runner-ele instalate (Proton / Wine, NexusDeck, implicit), runner-ul
  implicit (salvat în setările aplicației), ștergerea celor din NexusDeck, descărcarea GE-Proton
  de pe GitHub cu bannerul de progres.
- **Dashboard**: statisticile de joc (săptămâna / luna, cu graficul pe zile, totalul, sesiunile,
  cele mai jucate, luna aceasta, recente, biblioteca pe surse) și spațiul pe disc (jocuri,
  prefixe, runneri, shader cache, compatdata Steam), cu ștergerea celor nefolosite.
- **Configurare Launcher**: General (Big Picture la pornire, minimizare la pornirea jocului,
  tray, limita de viteză, notificările GE-Proton, exportul / importul bibliotecii), Performanță
  (GameMode / MangoHud global, compilarea shaderelor), Căi (folderele jocurilor, prefixelor și
  backup-urilor), Interfață (monitorul de resurse, fontul, scala); limba din General se aplică pe loc.
  Se salvează în setările aplicației, deci cele două rămân sincronizate. Actualizările
  aplicației rămân doar în aplicație.
- **Theme Centre**: galeria (preseturile și temele salvate, cu personalizarea și ștergerea lor),
  Studio-ul (previzualizarea live, numele, contrastul, culorile cu roata de culori, pattern-ul
  de fundal și iconițele lui), importul / exportul .json (exportul ajunge în Descărcări). Tema se
  aplică pe loc și se salvează în setările aplicației, la fel ca temele personalizate. Iconițele
  pattern-ului se aleg din toate iconițele lucide (categorii, căutare după nume sau etichete) sau
  se tastează în cele 3 sloturi; datele sunt în `ui/lucide.txt`, generat din fișierele aplicației.
- **Descărcările** (jos în bara laterală): progresul, viteza și ETA-ul, pauza / reluarea
  descărcărilor Epic (pauza rămâne salvată și după repornire, ca în aplicație), anularea și coada
  (Epic + GOG, una câte una, cel mult 3). La un joc Epic, Instalează deschide întâi fereastra cu
  folderul, spațiul necesar / liber și verificarea lui legendary.
- **Asistentul de dependențe** (Wine, Winetricks, GameMode, MangoHud, legendary): apare la pornire
  dacă lipsește ceva (cu „Nu afișa automat la pornire”) și din Configurare Launcher; instalează
  pachetele bifate prin managerul distribuției sau dă comanda pentru terminal.
- **Tux Runner**: 5 clicuri rapide pe logo deschid mini-jocul (Space / săgeata sus / clic pentru
  săritură); recordul se păstrează în setările aplicației, același ca în aplicație.
- **Cardul GE-Proton** (dreapta-jos): la 15 s după pornire, cel mult o dată la 6 ore, anunță o
  versiune nouă; „Sari peste versiune” sau Instalează (opțional devine runner-ul implicit și mută pe
  el jocurile care foloseau runner-ul implicit vechi). Se oprește din Configurare Launcher.
- **La pornire, ca în aplicație**: actualizările GOG (la 10 s), numele jocurilor Steam rămase
  „Steam Game 123” și ratingurile ProtonDB; mesajele de sincronizare cloud GOG / Epic ale salvărilor.
- **O singură instanță și scurtăturile**: `--launch <id>` pornește jocul; dacă NexusDeck rulează
  deja, a doua pornire îi trimite doar cererea (sau îi aduce fereastra în față).
- **Tray-ul** (Linux, libayatana-appindicator, ca aplicația): Deschide NexusDeck, Lansare rapidă
  (primele 6 jocuri după timpul de joc), Ieșire; „Închide în tray” și „Pornește în fundal” din
  Configurare Launcher sunt respectate.
- **Actualizările aplicației**: la pornire (și din Launcher Config / setările rapide) se caută un
  release `native-v*` mai nou; AppImage-ul și installer-ul de Windows se actualizează din aplicație,
  în rest se deschide pagina release-ului.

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
  apăsare). Comutatoarele interfeței și tema se aplică doar cât rulează aplicația (setările
  aplicației sunt doar citite).
- **Instalarea Epic și GOG** din „Neinstalate” → Instalează, cu progresul pe card și pe buton;
  din opțiuni (X) se poate anula. Folderul e „Folderul jocurilor” din setările aplicației, altfel
  cel implicit. Steam se instalează prin clientul Steam.
- Coperțile pot fi și fișiere locale (căi, `file://`, `asset://`) sau `data:`.

## Comenzi

| Tastatură | Controller | |
|---|---|---|
| Săgeți | D-pad, stick stâng | navigare (ține apăsat pentru repetare) |
| Enter / Space | A | pornește jocul, intră în sistem / „Not installed”, alege în meniuri |
| A | X | opțiunile jocului |
| Q / E | LB / RB | fila anterioară / următoare |
| Esc / Backspace | B | înapoi; din bibliotecă, înapoi la desktop |
| S sau / | Y | căutare (tastatura fizică scrie direct) |
| W | View / Select | setări rapide (LB / RB sau stânga / dreapta: fila) |
| | Start | înapoi la desktop |

Glifele de jos arată tastele sau butoanele controller-ului, după ultimul dispozitiv folosit.
Mouse-ul merge și el: un click selectează cardul, al doilea îl pornește.
Cât rulează un joc, fereastra se minimizează și revine când jocul se închide.

## Ce urmărim

- **Dimensiunea**: binarul release are ~22 MB (cu fonturile și traducerile incluse), față de
  AppImage-ul aplicației Tauri, cu WebKitGTK (comparația e pe site, secțiunea NexusDeck 2).

Artwork-ul se descarcă de pe CDN-ul Steam și se ține în `~/.cache/nexusdeck-bp-proto`.
