// Mesajele din nexusdeck-core (erori, progres) sunt scrise în română, ca în backend-ul aplicației.
// Cu interfața în engleză le traducem aici, după tipar: `{}` ține locul unei valori (o cale, un
// cod HTTP, o eroare de sistem), care e la rândul ei tradusă dacă e tot un mesaj din core.

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(true);

pub fn set_language(lang: &str) {
    ENGLISH.store(lang != "ro", Ordering::Relaxed);
}

const TABLE: &[(&str, &str)] = &[
    // emulation.rs
    ("Sistemul nu are nevoie de BIOS.", "This system does not need a BIOS."),
    ("Folderul RetroArch nu a fost găsit.", "The RetroArch folder was not found."),
    ("Folderul de BIOS nu a fost găsit.", "The BIOS folder was not found."),
    ("Emulatorul ales nu folosește un folder de BIOS cunoscut.", "The selected emulator does not use a known BIOS folder."),
    ("Fișierul nu pare un BIOS (dimensiune neobișnuită).", "The file does not look like a BIOS (unusual size)."),
    ("Nume de fișier invalid.", "Invalid file name."),
    ("Niciun emulator instalat pentru {}. Instalează unul dintre: {}.", "No emulator installed for {}. Install one of: {}."),
    ("Folderul de date nu a fost găsit.", "The data folder was not found."),
    (
        "RetroArch nu are instalat niciun core pentru {} ({}). Instalează-l din RetroArch: Online Updater → Core Downloader.",
        "RetroArch has no core installed for {} ({}). Install one from RetroArch: Online Updater → Core Downloader.",
    ),
    ("RetroArch nu este instalat.", "RetroArch is not installed."),
    ("Nu s-a putut determina folderul RetroArch.", "Could not determine the RetroArch folder."),
    ("Arhivă invalidă: {}", "Invalid archive: {}"),
    ("Arhiva nu conține {}", "The archive does not contain {}"),
    ("Instalarea automată a emulatoarelor e disponibilă doar pe Linux.", "Automatic emulator installation is only available on Linux."),
    ("Emulatorul nu are pachet Flatpak.", "This emulator has no Flatpak package."),
    (
        "Flatpak nu este instalat. Instalează-l din managerul de pachete al distribuției (ex. `sudo pacman -S flatpak`).",
        "Flatpak is not installed. Install it with your distribution's package manager (e.g. `sudo pacman -S flatpak`).",
    ),
    ("Nu s-a putut porni flatpak: {}", "Could not start flatpak: {}"),
    ("eroare necunoscută", "unknown error"),
    ("Eroare necunoscută", "Unknown error"),
    ("Instalarea {} a eșuat: {}", "Installing {} failed: {}"),
    // epic*.rs
    ("Nu există o sesiune Epic activă. Conectează-te mai întâi la Epic Games.", "No active Epic session. Sign in to Epic Games first."),
    ("Fișierul epic_session.json este invalid: {}", "epic_session.json is invalid: {}"),
    ("Nu s-a putut determina folderul HOME.", "Could not determine the HOME folder."),
    ("Nu s-a putut crea ~/.config/legendary: {}", "Could not create ~/.config/legendary: {}"),
    ("Nu s-a putut scrie user.json pentru legendary: {}", "Could not write user.json for legendary: {}"),
    ("legendary nu a putut fi pornit: {}", "legendary could not be started: {}"),
    ("legendary nu a răspuns în {} s", "legendary did not answer within {} s"),
    ("Verificarea actualizărilor Epic a eșuat: {}", "Checking for Epic updates failed: {}"),
    ("Există deja o descărcare în desfășurare.", "A download is already in progress."),
    ("Nu s-a putut crea folderul de instalare: {}", "Could not create the install folder: {}"),
    ("Se inițializează descărcarea...", "Initializing download..."),
    ("Nu s-a putut porni legendary: {}", "Could not start legendary: {}"),
    ("Descărcare pusă pe pauză.", "Download paused."),
    ("Actualizare anulată; jocul rămâne la versiunea instalată.", "Update cancelled; the game stays at the installed version."),
    ("Descărcare anulată și fișierele parțiale au fost șterse.", "Download cancelled and partial files deleted."),
    ("Se creează și se inițializează prefixul Wine/Proton...", "Creating and initializing the Wine/Proton prefix..."),
    ("Instalare și configurare prefix finalizate!", "Installation and prefix setup complete!"),
    ("Instalarea nu a putut fi verificată pe disc. Dezinstalează și reîncearcă.", "The installation could not be verified on disk. Uninstall and try again."),
    ("Instalarea a eșuat (cod ieșire non-zero).", "Installation failed (non-zero exit code)."),
    ("Eroare la descărcarea librăriei Epic: {}", "Error downloading the Epic library: {}"),
    ("Răspuns JSON invalid de la Epic: {}", "Invalid JSON response from Epic: {}"),
    ("JSON-ul lipit nu este valid.", "The pasted JSON is not valid."),
    ("Nu s-a găsit câmpul 'authorizationCode' în JSON.", "The 'authorizationCode' field was not found in the JSON."),
    ("Eroare la citirea răspunsului OAuth: {}", "Error reading the OAuth response: {}"),
    ("Autentificare Epic eșuată: {}", "Epic sign-in failed: {}"),
    ("Lipsește access_token din răspunsul Epic.", "access_token is missing from the Epic response."),
    ("Nu ești autentificat în Epic Games. Te rugăm să te loghezi mai întâi.", "You are not signed in to Epic Games. Please sign in first."),
    ("Fișierul de sesiune Epic este corupt.", "The Epic session file is corrupt."),
    ("Eroare la reînnoirea sesiunii Epic: {}", "Error renewing the Epic session: {}"),
    ("Răspuns invalid la refresh token: {}", "Invalid refresh token response: {}"),
    ("Sesiunea Epic a expirat. Te rugăm să te autentifici din nou.", "The Epic session has expired. Please sign in again."),
    // gog*.rs
    ("GOG nu a putut fi contactat: {}", "GOG could not be reached: {}"),
    ("GOG a refuzat autentificarea (HTTP {}). Încearcă din nou cu un cod nou.", "GOG refused the sign-in (HTTP {}). Try again with a new code."),
    ("Răspuns GOG neașteptat: {}", "Unexpected GOG response: {}"),
    ("Codul de autorizare nu e valid.", "The authorization code is not valid."),
    ("Nu ești conectat la GOG.", "You are not signed in to GOG."),
    ("nu ești conectat la GOG", "you are not signed in to GOG"),
    ("Sesiunea GOG a expirat. Conectează-te din nou.", "The GOG session has expired. Sign in again."),
    ("Biblioteca GOG nu a putut fi citită: {}", "The GOG library could not be read: {}"),
    ("Se instalează deja un joc GOG.", "A GOG game is already being installed."),
    ("Jocul nu are un instalator disponibil.", "The game has no installer available."),
    ("Link de descărcare lipsă.", "Download link missing."),
    ("Linkul de descărcare GOG nu a putut fi obținut: {}", "The GOG download link could not be obtained: {}"),
    ("Linkul de descărcare GOG lipsește.", "The GOG download link is missing."),
    ("Descărcare eșuată (HTTP {}).", "Download failed (HTTP {})."),
    ("Descărcare eșuată (HTTP {})", "Download failed (HTTP {})"),
    ("Descărcare întreruptă: {}", "Download interrupted: {}"),
    ("Se rulează instalatorul GOG...", "Running the GOG installer..."),
    ("Fișierul instalatorului nu a fost găsit după descărcare.", "The installer file was not found after the download."),
    ("Instalatorul nu a putut fi pornit: {}", "The installer could not be started: {}"),
    (
        "Instalatorul s-a încheiat ({}), dar executabilul jocului nu a fost găsit în {}.",
        "The installer finished ({}), but the game executable was not found in {}.",
    ),
    ("Lipsește prefixul Wine pentru instalare.", "The Wine prefix for the installation is missing."),
    ("Folderul jocului nu există.", "The game folder does not exist."),
    ("Folderul nu pare a fi un joc GOG; nu a fost șters.", "The folder does not look like a GOG game; it was not deleted."),
    ("Jocul nu are un build GOG Galaxy (fără salvări în cloud).", "The game has no GOG Galaxy build (no cloud saves)."),
    ("Manifest fără clientId.", "Manifest without clientId."),
    ("Manifest fără clientSecret.", "Manifest without clientSecret."),
    ("cloudul GOG a răspuns HTTP {}", "the GOG cloud answered HTTP {}"),
    ("GOG nu a dat acces la cloudul jocului", "GOG did not grant access to the game's cloud"),
    ("urcarea {} a eșuat (HTTP {})", "uploading {} failed (HTTP {})"),
    ("descărcarea {} a eșuat (HTTP {})", "downloading {} failed (HTTP {})"),
    // launch.rs
    ("nu a putut porni: {}", "could not start: {}"),
    ("Fișierul jocului nu mai există: {}", "The game file no longer exists: {}"),
    (
        "`legendary` nu este instalat. Instalează-l (de ex. `pip install legendary-gl` sau din depozitele distribuției) ca să poți lansa jocuri Epic.",
        "`legendary` is not installed. Install it (e.g. `pip install legendary-gl` or from your distribution's repositories) to launch Epic games.",
    ),
    ("Utilitarul 'xdg-open' lipsește de pe sistem.", "The 'xdg-open' utility is missing."),
    ("Executabilul nu există pe disc: {}", "The executable does not exist on disk: {}"),
    (
        "Runner-ul ales pentru acest joc nu există pe disc:\n{}\nAlege alt runner în setările jocului (ex. o versiune GE-Proton instalată).",
        "The runner selected for this game does not exist on disk:\n{}\nPick another runner in the game settings (e.g. an installed GE-Proton version).",
    ),
    ("Nu s-a găsit niciun runner Wine/Proton valid.", "No valid Wine/Proton runner was found."),
    ("Gamescope este activat pentru acest joc, dar `gamescope` nu este instalat.", "Gamescope is enabled for this game, but `gamescope` is not installed."),
    ("Procesul pornit de NexusDeck s-a încheiat după {} s: {}", "The process started by NexusDeck ended after {} s: {}"),
    ("Procesul pornit de NexusDeck s-a încheiat", "The process started by NexusDeck ended"),
    ("Lansarea a eșuat ({})", "Launch failed ({})"),
    ("cod de ieșire {}", "exit code {}"),
    (
        "Nu am detectat pornirea jocului în 5 minute; starea de rulare a fost resetată.",
        "The game was not detected as running within 5 minutes; the running state was reset.",
    ),
    ("Procesul nu a fost găsit.", "The process was not found."),
    // library, metadata, profile, shortcuts
    ("Fără conexiune la Steam/ProtonDB: {}", "No connection to Steam/ProtonDB: {}"),
    ("Nu s-a putut scrie fișierul: {}", "Could not write the file: {}"),
    ("Nu s-a putut citi fișierul: {}", "Could not read the file: {}"),
    ("Fișierul selectat nu este un profil NexusDeck valid.", "The selected file is not a valid NexusDeck profile."),
    ("Versiune de profil nesuportată.", "Unsupported profile version."),
    ("Folderul home nu a fost găsit.", "The home folder was not found."),
    ("Folderul Desktop nu a fost găsit.", "The Desktop folder was not found."),
    // runner_install.rs
    ("Eroare rețea GitHub: {}", "GitHub network error: {}"),
    ("Eroare descărcare: {}", "Download error: {}"),
    ("Nu s-a putut crea fișierul temporar: {}", "Could not create the temporary file: {}"),
    ("Eroare citire arhivă: {}", "Error reading the archive: {}"),
    ("Se descarcă {}... {}%", "Downloading {}... {}%"),
    ("Se descarcă {}...", "Downloading {}..."),
    ("Descărcare incompletă. Încearcă din nou.", "Incomplete download. Try again."),
    ("Nu s-a putut înlocui versiunea veche: {}", "Could not replace the old version: {}"),
    ("Nu s-a putut finaliza instalarea: {}", "Could not finish the installation: {}"),
    ("Arhiva descărcată este goală.", "The downloaded archive is empty."),
    ("URL de descărcare nepermis.", "Download URL not allowed."),
    ("Se dezarhivează în ~/.nexusdeck/runners...", "Extracting to ~/.nexusdeck/runners..."),
    ("Poți șterge doar runner-ii instalați în ~/.nexusdeck/runners.", "You can only delete runners installed in ~/.nexusdeck/runners."),
    ("Nu s-a putut șterge: {}", "Could not delete: {}"),
    // sysdeps.rs
    ("Această funcție este disponibilă doar pe Linux.", "This feature is only available on Linux."),
    ("Nu există pachete selectate pentru instalare.", "No packages are selected for installation."),
    ("Lista de pachete este invalidă.", "The package list is invalid."),
    (
        "Utilitarul 'pkexec' (Polkit) nu este instalat. Rulează comanda manual în terminal.",
        "The 'pkexec' (Polkit) utility is not installed. Run the command manually in a terminal.",
    ),
    ("Manager de pachete nesuportat pentru instalare automată.", "Unsupported package manager for automatic installation."),
    ("Autentificarea a fost anulată de utilizator.", "Authentication was cancelled by the user."),
    ("Instalarea a eșuat: {}", "Installation failed: {}"),
    ("Toate dependențele selectate au fost instalate cu succes!", "All selected dependencies were installed successfully!"),
    (
        "Nu s-au putut instala: {}. Restul pachetelor selectate au fost instalate. legendary nu există în toate depozitele; instalează-l cu `pipx install legendary-gl`.",
        "Could not install: {}. The rest of the selected packages were installed. legendary is not in every repository; install it with `pipx install legendary-gl`.",
    ),
    (
        "Nu s-au putut instala: {}. Restul pachetelor selectate au fost instalate.",
        "Could not install: {}. The rest of the selected packages were installed.",
    ),
    // wine_tools.rs
    ("Instalare finalizată cu succes!", "Installation completed successfully!"),
    ("Instalarea a fost anulată sau nu s-a găsit niciun executabil nou.", "The installation was cancelled or no new executable was found."),
    ("Directorul jocului nu a putut fi găsit pe disc.", "The game folder could not be found on disk."),
    ("Nu s-a putut deschide folderul pe Windows: {}", "Could not open the folder on Windows: {}"),
    ("Nu s-a putut deschide folderul pe Linux: {}", "Could not open the folder on Linux: {}"),
    ("Eroare la rularea executabilului în prefix: {}", "Error running the executable in the prefix: {}"),
    ("Jocul nu are un Wine/Proton Prefix configurat.", "The game has no Wine/Proton prefix configured."),
    ("Utilitarul 'winetricks' nu este instalat pe sistem.", "The 'winetricks' utility is not installed."),
    ("Nu s-a putut porni Winetricks: {}", "Could not start Winetricks: {}"),
    ("Winetricks este disponibil doar pe Linux.", "Winetricks is only available on Linux."),
    ("itch.io nu răspunde: {}", "itch.io is not responding: {}"),
    ("Cheia API itch.io nu e validă sau a fost ștearsă.", "The itch.io API key isn't valid or was deleted."),
    ("Conectează-te mai întâi la itch.io.", "Connect to itch.io first."),
    ("Jocul nu are un fișier de descărcat pentru Windows sau Linux.", "The game has no download for Windows or Linux."),
    ("Fișierul jocului lipsește.", "The game's file is missing."),
    ("Arhiva nu poate fi citită: {}", "The archive can't be read: {}"),
    ("Eroare la dezarhivare: {}", "Error while unpacking: {}"),
    ("Pentru arhiva {} e nevoie de 7z (p7zip) sau bsdtar.", "The archive {} needs 7z (p7zip) or bsdtar."),
    ("Jocul a fost descărcat în {}, dar executabilul nu a fost găsit. Alege-l în setările jocului.", "The game was downloaded to {}, but its executable wasn't found. Choose it in the game's settings."),
    ("Se instalează deja un joc itch.io.", "An itch.io game is already being installed."),
    ("Folderul nu pare a fi un joc itch.io instalat de NexusDeck; nu a fost șters.", "The folder doesn't look like an itch.io game installed by NexusDeck; it wasn't deleted."),
    ("nile nu este instalat. Instalează-l (vezi documentația NexusDeck › Amazon) sau instalează Heroic.", "nile isn't installed. Install it (see the NexusDeck docs › Amazon) or install Heroic."),
    ("nile nu a putut fi pornit: {}", "nile could not be started: {}"),
    ("nile a eșuat ({})", "nile failed ({})"),
    ("nile nu a dat adresa de login.", "nile didn't return a login address."),
    ("Lipește adresa amazon.com la care ai ajuns după login (conține openid.oa2.authorization_code).", "Paste the amazon.com address you landed on after logging in (it contains openid.oa2.authorization_code)."),
    ("Login-ul Amazon nu a reușit. Încearcă din nou.", "The Amazon login didn't succeed. Try again."),
    ("Conectează-te mai întâi la Amazon.", "Connect to Amazon first."),
    ("nile nu a găsit comanda jocului (fuel.json).", "nile couldn't find the game's command (fuel.json)."),
    ("Instalarea nile s-a încheiat ({}), dar jocul nu apare ca instalat.", "The nile install ended ({}), but the game isn't listed as installed."),
    ("Se instalează deja un joc Amazon.", "An Amazon game is already being installed."),
    ("Pe Windows instalează aplicația de pe site-ul oficial; NexusDeck îi găsește apoi jocurile.", "On Windows, install the app from its official site; NexusDeck then finds its games."),
    ("Instalatorul nu a putut fi pornit: {}", "The installer could not be started: {}"),
    ("Instalarea {} nu s-a încheiat ({}). Încearcă din nou.", "The {} installation didn't finish ({}). Try again."),
    ("Dezinstalează jocul din {}, apoi resincronizează.", "Uninstall the game from {}, then resync."),
    ("Componentă necunoscută: {}", "Unknown component: {}"),
    (
        "Nu s-a găsit niciun emulator de terminal (konsole, gnome-terminal, kitty, alacritty, xterm).",
        "No terminal emulator was found (konsole, gnome-terminal, kitty, alacritty, xterm).",
    ),
    ("Nu s-a putut deschide terminalul: {}", "Could not open the terminal: {}"),
];

/// Potrivește tot textul pe tipar; întoarce valorile din locul fiecărui `{}`
fn capture<'a>(pattern: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let parts: Vec<&str> = pattern.split("{}").collect();
    let mut rest = text.strip_prefix(parts[0])?;
    let mut caps = Vec::new();
    for (i, lit) in parts.iter().enumerate().skip(1) {
        let last = i == parts.len() - 1;
        let at = if last {
            if !rest.ends_with(lit) {
                return None;
            }
            rest.len() - lit.len()
        } else if lit.is_empty() {
            return None;
        } else {
            rest.find(lit)?
        };
        caps.push(&rest[..at]);
        rest = &rest[at + lit.len()..];
    }
    (parts.len() > 1 || rest.is_empty()).then_some(caps)
}

fn translate(text: &str, depth: u8) -> Option<String> {
    if depth > 3 {
        return None;
    }
    for (ro, en) in TABLE {
        if let Some(caps) = capture(ro, text) {
            let mut out = String::new();
            for (i, part) in en.split("{}").enumerate() {
                if i > 0 {
                    let v = caps.get(i - 1).copied().unwrap_or("");
                    out.push_str(&translate(v, depth + 1).unwrap_or_else(|| v.to_string()));
                }
                out.push_str(part);
            }
            return Some(out);
        }
    }
    None
}

/// Mesajul din core în limba interfeței (în română rămâne cum e)
pub fn localize(text: &str) -> String {
    if !ENGLISH.load(Ordering::Relaxed) {
        return text.to_string();
    }
    translate(text, 0).unwrap_or_else(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_plain_and_nested_messages() {
        set_language("en");
        assert_eq!(localize("Jocul nu are un Wine/Proton Prefix configurat."), "The game has no Wine/Proton prefix configured.");
        assert_eq!(
            localize("Instalarea PCSX2 a eșuat: eroare necunoscută"),
            "Installing PCSX2 failed: unknown error"
        );
        assert_eq!(localize("Descărcare eșuată (HTTP 404)."), "Download failed (HTTP 404).");
        assert_eq!(localize("Se descarcă GE-Proton10-1... 42%"), "Downloading GE-Proton10-1... 42%");
        assert_eq!(localize("something else"), "something else");
        set_language("ro");
        assert_eq!(localize("Nume de fișier invalid."), "Nume de fișier invalid.");
        set_language("en");
    }
}
