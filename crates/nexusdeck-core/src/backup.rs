use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct BackupEntry {
    pub id: String,
    pub game_id: String,
    pub filename: String,
    pub label: String, // "" (manual) sau "AUTO_PRE_RESTORE"
    pub created_at: u64,
    pub size_bytes: u64,
    pub file_count: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct BackupManifest {
    pub entries: Vec<BackupEntry>,
}

/// Manifestul e citit, modificat și rescris. Două operații simultane (de ex. dublu click pe
/// "Create Backup") s-ar suprascrie reciproc și ar lăsa zip-uri orfane, necontorizate.
/// Toate comenzile care ating manifestul iau acest lock; funcțiile `*_internal` NU îl iau
/// (restore apelează create_backup_internal cât ține deja lock-ul).
static BACKUP_LOCK: Mutex<()> = Mutex::new(());

/// Contor pentru ID-uri unice chiar și în aceeași milisecundă.
static BACKUP_SEQ: AtomicU64 = AtomicU64::new(0);

const AUTO_LABEL: &str = "AUTO_PRE_RESTORE";

/// Eticheta backup-urilor automate făcute înainte de fiecare lansare (opțional, per joc).
const LAUNCH_LABEL: &str = "AUTO_PRE_LAUNCH";
const DEFAULT_LAUNCH_KEEP: usize = 3;

/// Intrare rezervată în zip: datele de modificare originale ale fișierelor (secunde Unix).
/// Formatul ZIP le-ar pierde la restaurare, iar unele jocuri aleg "cea mai recentă salvare" după dată.
const META_ENTRY: &str = ".nexusdeck_meta.json";

/// Plafon pentru dimensiunea necomprimată a unui backup (protecție împotriva unui save_path greșit).
const MAX_BACKUP_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Limitele la restaurare: totalul dezarhivat, numărul de intrări și metadatele interne
const MAX_RESTORE_BYTES: u64 = MAX_BACKUP_BYTES;
const MAX_RESTORE_ENTRIES: usize = 100_000;
const MAX_META_BYTES: u64 = 16 * 1024 * 1024;

/// Foldere direct din home care nu pot fi folderul de salvări al unui singur joc.
const UNSAFE_HOME_CHILDREN: &[&str] = &[
    "documents", "downloads", "desktop", "pictures", "music", "videos", "games",
    ".local", ".config", ".cache", ".var", ".steam", ".wine",
];

/// Câte snapshot-uri automate (înainte de restore) păstrăm per joc.
const MAX_AUTO_SNAPSHOTS: usize = 5;

/// Câte fișiere inspectăm cel mult într-un folder candidat la auto-detectare.
const MAX_FILES_SCANNED: usize = 5000;

fn lock_backups() -> MutexGuard<'static, ()> {
    BACKUP_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn io_err<E: std::fmt::Display>(e: E) -> String {
    format!("ERR_IO:{}", e)
}

/// Expandează doar `~` și `~/...` (nu și `~utilizator`, care ar produce o cale greșită).
fn resolve_tilde(path_str: &str) -> PathBuf {
    let trimmed = path_str.trim();
    if trimmed == "~" || trimmed.starts_with("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(trimmed.replacen('~', &home, 1));
        }
    }
    PathBuf::from(trimmed)
}

fn sanitize_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        "unknown_game".to_string()
    } else {
        cleaned
    }
}

// ---------- Folderul backup-urilor (implicit ~/.config/nexusdeck/backups, sau unul ales) ----------

const SETTINGS_FILE: &str = "backup_settings.json";

#[derive(Serialize, Deserialize, Default)]
struct BackupSettings {
    /// Gol = folderul implicit
    #[serde(default)]
    dir: String,
}

fn nexus_config_dir() -> PathBuf {
    let mut dir = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    dir.push("nexusdeck");
    dir
}

fn default_backups_root() -> PathBuf {
    nexus_config_dir().join("backups")
}

fn read_settings() -> BackupSettings {
    fs::read_to_string(nexus_config_dir().join(SETTINGS_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn write_settings(settings: &BackupSettings) -> Result<(), String> {
    let dir = nexus_config_dir();
    fs::create_dir_all(&dir).map_err(io_err)?;
    let path = dir.join(SETTINGS_FILE);
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(settings).map_err(io_err)?).map_err(io_err)?;
    fs::rename(tmp, path).map_err(io_err)
}

fn backups_root() -> PathBuf {
    let settings = read_settings();
    let dir = settings.dir.trim();
    if dir.is_empty() {
        default_backups_root()
    } else {
        resolve_tilde(dir)
    }
}

/// Doar calculează calea (nu creează nimic pe disc).
fn game_backup_dir_path(game_id: &str) -> PathBuf {
    backups_root().join(sanitize_id(game_id))
}

fn get_game_backup_dir(game_id: &str) -> Result<PathBuf, String> {
    let dir = game_backup_dir_path(game_id);
    fs::create_dir_all(&dir).map_err(io_err)?;
    Ok(dir)
}

fn manifest_path(backup_dir: &Path) -> PathBuf {
    backup_dir.join("manifest.json")
}

fn read_manifest(backup_dir: &Path) -> BackupManifest {
    let path = manifest_path(backup_dir);
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        // Nu există încă (primul backup) sau nu poate fi citit: reconstruim din ce e pe disc
        Err(_) => return rebuild_manifest_from_disk(backup_dir),
    };
    match serde_json::from_str::<BackupManifest>(&raw) {
        Ok(mut m) => {
            // Manifestul poate veni dintr-un folder de backup importat: un nume de fișier cu
            // separatori sau `..` ar face ca ștergerea/restaurarea să atingă fișiere din afara lui.
            m.entries.retain(|e| is_plain_file_name(&e.filename));
            m
        }
        Err(_) => {
            // Înainte: manifest corupt => listă goală, iar următorul backup rescria manifestul
            // doar cu el însuși. Toate backup-urile vechi dispăreau din aplicație (zip-urile rămâneau
            // orfane). Păstrăm fișierul stricat și refacem lista din zip-uri.
            let _ = fs::copy(&path, path.with_extension(format!("json.corrupt-{}", now_unix())));
            rebuild_manifest_from_disk(backup_dir)
        }
    }
}

/// Doar un nume simplu de fișier (fără separatori, `..`, litere de unitate)
fn is_plain_file_name(name: &str) -> bool {
    crate::fsutil::safe_relative_path(name).is_some_and(|p| p.components().count() == 1)
}

/// Lista de backup-uri refăcută din fișierele `bkp_*.zip` din folder (eticheta se pierde,
/// restul se recalculează din fișier).
fn rebuild_manifest_from_disk(backup_dir: &Path) -> BackupManifest {
    let mut entries = Vec::new();
    let game_id = backup_dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let Ok(dir) = fs::read_dir(backup_dir) else {
        return BackupManifest { entries };
    };
    for item in dir.flatten() {
        if let Some(entry) = entry_from_zip(&item.path(), &game_id) {
            entries.push(entry);
        }
    }
    entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    BackupManifest { entries }
}

fn is_backup_zip_name(name: &str) -> bool {
    name.starts_with("bkp_") && name.ends_with(".zip")
}

/// Intrarea de manifest pentru un zip găsit pe disc (fără etichetă: ea există doar în manifest).
fn entry_from_zip(path: &Path, game_id: &str) -> Option<BackupEntry> {
    let filename = path.file_name()?.to_string_lossy().to_string();
    if !is_backup_zip_name(&filename) {
        return None;
    }
    let id = filename.strip_suffix(".zip")?.to_string();
    let meta = fs::metadata(path).ok()?;
    let file_count = File::open(path)
        .ok()
        .and_then(|f| ZipArchive::new(f).ok())
        .map(|a| a.file_names().filter(|n| *n != META_ENTRY).count())
        .unwrap_or(0);
    if file_count == 0 {
        return None; // zip nevalid sau gol: nu are ce restaura
    }
    let created_at = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some(BackupEntry {
        id,
        game_id: game_id.to_string(),
        filename,
        label: String::new(),
        created_at,
        size_bytes: meta.len(),
        file_count,
    })
}

fn write_manifest(backup_dir: &Path, manifest: &BackupManifest) -> Result<(), String> {
    let path = manifest_path(backup_dir);
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(manifest).map_err(io_err)?;
    fs::write(&tmp, json).map_err(io_err)?;
    fs::rename(tmp, path).map_err(io_err)?;
    Ok(())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// ID unic: milisecunde + contor (formatul vechi `bkp_{secunde}_{nr_fișiere}` putea coincide
/// pentru două backup-uri din aceeași secundă, iar al doilea zip îl suprascria pe primul).
fn new_backup_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("bkp_{}_{}", millis, seq)
}

/// Refuză directoare care nu pot fi folderul de salvări al unui joc: rădăcina sistemului,
/// home-ul utilizatorului sau un strămoș al lui (ex. `/home`). Un `~` sau `/` introdus din greșeală
/// ar încerca să arhiveze (sau să suprascrie) tot contul.
fn ensure_sane_save_dir(dir: &Path) -> Result<(), String> {
    let canon = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if canon.parent().is_none() {
        return Err("ERR_SAVE_DIR_UNSAFE".to_string());
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            let home_canon = fs::canonicalize(&home).unwrap_or_else(|_| PathBuf::from(&home));
            if home_canon.starts_with(&canon) {
                return Err("ERR_SAVE_DIR_UNSAFE".to_string());
            }
            // Foldere generale din home (~/Documents, ~/.local ...): un restore ar scrie peste
            // fișiere care nu țin de joc. Folderele de joc direct în home (~/.factorio) rămân permise.
            if canon.parent() == Some(home_canon.as_path()) {
                let name = canon
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if UNSAFE_HOME_CHILDREN.contains(&name.as_str()) {
                    return Err("ERR_SAVE_DIR_UNSAFE".to_string());
                }
            }
        }
    }
    Ok(())
}

/// Colectează fișierele de arhivat și verifică plafonul de dimensiune.
fn collect_backup_files(src_dir: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    let mut total_bytes: u64 = 0;

    for entry in WalkDir::new(src_dir)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        // O singură interogare de metadate; urmează symlink-urile către fișiere, ca înainte
        let Ok(meta) = fs::metadata(path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(rel) = path.strip_prefix(src_dir) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str.is_empty() {
            continue;
        }

        total_bytes = total_bytes.saturating_add(meta.len());
        if total_bytes > MAX_BACKUP_BYTES {
            return Err("ERR_SAVE_DIR_TOO_LARGE".to_string());
        }
        files.push((path.to_path_buf(), rel_str));
    }

    Ok(files)
}

/// Scrie arhiva zip la `zip_path`; întoarce numărul de fișiere efectiv arhivate.
/// Fișierele sunt citite în flux (nu integral în memorie), iar cele dispărute între timp sunt omise.
fn write_zip(zip_path: &Path, files: &[(PathBuf, String)]) -> Result<usize, String> {
    let file = File::create(zip_path).map_err(io_err)?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(3))
        .unix_permissions(0o644);

    let mut written: usize = 0;
    let mut mtimes: BTreeMap<String, u64> = BTreeMap::new();
    for (abs_path, rel_name) in files {
        // Deschidem ÎNAINTE de start_file: un fișier șters între timp nu lasă o intrare goală
        let Ok(source) = File::open(abs_path) else {
            continue;
        };
        if let Some(secs) = source
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
        {
            mtimes.insert(rel_name.clone(), secs);
        }
        let mut reader = BufReader::new(source);

        zip.start_file(rel_name.as_str(), options).map_err(io_err)?;
        std::io::copy(&mut reader, &mut zip).map_err(io_err)?;
        written += 1;
    }

    // Datele de modificare originale, într-o intrare rezervată (la restore le punem înapoi)
    if !mtimes.is_empty() {
        if let Ok(json) = serde_json::to_vec(&mtimes) {
            zip.start_file(META_ENTRY, options).map_err(io_err)?;
            let mut bytes: &[u8] = &json;
            std::io::copy(&mut bytes, &mut zip).map_err(io_err)?;
        }
    }

    zip.finish().map_err(io_err)?;
    Ok(written)
}

fn create_backup_internal(
    game_id: &str,
    save_path: &str,
    label: Option<String>,
) -> Result<BackupEntry, String> {
    let src_dir = resolve_tilde(save_path);
    if !src_dir.exists() || !src_dir.is_dir() {
        return Err("ERR_SAVE_DIR_MISSING".to_string());
    }
    ensure_sane_save_dir(&src_dir)?;

    let files_to_zip = collect_backup_files(&src_dir)?;
    if files_to_zip.is_empty() {
        return Err("ERR_SAVE_DIR_EMPTY".to_string());
    }

    let backup_dir = get_game_backup_dir(game_id)?;
    let ts = now_unix();

    let mut id = new_backup_id();
    while backup_dir.join(format!("{}.zip", id)).exists() {
        id = new_backup_id();
    }
    let filename = format!("{}.zip", id);
    let zip_path = backup_dir.join(&filename);

    // Scriem într-un fișier temporar și îl redenumim la final: o eroare la jumătate
    // (disc plin, fișier ilizibil) nu lasă un zip parțial, fără intrare în manifest.
    let tmp_path = backup_dir.join(format!("{}.zip.tmp", id));
    let file_count = match write_zip(&tmp_path, &files_to_zip) {
        Ok(n) => n,
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }
    };
    if file_count == 0 {
        let _ = fs::remove_file(&tmp_path);
        return Err("ERR_SAVE_DIR_EMPTY".to_string());
    }
    if let Err(e) = fs::rename(&tmp_path, &zip_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(io_err(e));
    }

    let size_bytes = fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0);
    let entry = BackupEntry {
        id,
        game_id: game_id.to_string(),
        filename,
        label: label.unwrap_or_default().trim().to_string(),
        created_at: ts,
        size_bytes,
        file_count,
    };

    // La primul backup manifestul nu există și e refăcut din zip-urile de pe disc, care îl conțin
    // deja pe cel abia scris: fără `retain`, intrarea apărea de două ori în listă.
    let mut manifest = read_manifest(&backup_dir);
    manifest.entries.retain(|e| e.id != entry.id);
    manifest.entries.insert(0, entry.clone());
    write_manifest(&backup_dir, &manifest)?;

    Ok(entry)
}

/// Păstrează doar cele mai recente `MAX_AUTO_SNAPSHOTS` snapshot-uri automate (cele create
/// înainte de un restore); altfel s-ar acumula la nesfârșit, câte unul la fiecare restore.
fn prune_auto_snapshots(backup_dir: &Path, keep_id: Option<&str>) {
    prune_labeled(backup_dir, AUTO_LABEL, MAX_AUTO_SNAPSHOTS, keep_id);
}

/// Păstrează cele mai recente `max` backup-uri cu eticheta `label` și le șterge pe celelalte.
fn prune_labeled(backup_dir: &Path, label: &str, max: usize, keep_id: Option<&str>) {
    let mut manifest = read_manifest(backup_dir);
    let mut entries = std::mem::take(&mut manifest.entries);
    entries.sort_by(|a, b| b.created_at.cmp(&a.created_at)); // cele mai noi primele

    let mut kept_autos: usize = 0;
    let mut removed_any = false;
    let mut retained: Vec<BackupEntry> = Vec::with_capacity(entries.len());

    for entry in entries {
        // Backup-ul care tocmai se restaurează nu se șterge, chiar dacă e un snapshot automat vechi:
        // altfel restaurarea celui de-al 5-lea snapshot îl elimina din listă (și de pe disc).
        if entry.label == label && keep_id != Some(entry.id.as_str()) {
            if kept_autos >= max {
                let _ = fs::remove_file(backup_dir.join(&entry.filename));
                removed_any = true;
                continue;
            }
            kept_autos += 1;
        }
        retained.push(entry);
    }

    manifest.entries = retained;
    if removed_any {
        let _ = write_manifest(backup_dir, &manifest);
    }
}

fn restore_backup_internal(
    game_id: &str,
    backup_id: &str,
    save_path: &str,
) -> Result<(), String> {
    let backup_dir = get_game_backup_dir(game_id)?;
    let manifest = read_manifest(&backup_dir);
    let entry = manifest
        .entries
        .iter()
        .find(|e| e.id == backup_id)
        .ok_or_else(|| "ERR_BACKUP_NOT_FOUND".to_string())?;

    let zip_path = backup_dir.join(&entry.filename);
    if !zip_path.exists() {
        return Err("ERR_BACKUP_NOT_FOUND".to_string());
    }

    let target_dir = resolve_tilde(save_path);
    ensure_sane_save_dir(&target_dir)?;

    // Pasul 1: validăm TOATĂ arhiva înainte să atingem vreun fișier existent. O singură intrare
    // invalidă nu mai poate lăsa folderul de salvări restaurat pe jumătate.
    let file = File::open(&zip_path).map_err(io_err)?;
    let mut archive = ZipArchive::new(file).map_err(io_err)?;

    // Căile relative validate (ambele tipuri de separator, fără `..`, fără căi absolute sau
    // litere de unitate) și dimensiunea totală dezarhivată, verificată înainte de orice scriere.
    if archive.len() > MAX_RESTORE_ENTRIES {
        return Err("ERR_BACKUP_TOO_LARGE".to_string());
    }
    let mut plan: Vec<(usize, PathBuf, bool, String)> = Vec::with_capacity(archive.len());
    let mut declared_total: u64 = 0;
    for i in 0..archive.len() {
        let zip_file = archive.by_index(i).map_err(io_err)?;
        if zip_file.name() == META_ENTRY {
            continue; // intrare internă, nu face parte din salvările jocului
        }
        let is_dir = zip_file.is_dir();
        if zip_file.enclosed_name().is_none() {
            return Err("ERR_INVALID_ARCHIVE".to_string());
        }
        let name = zip_file.name().to_string();
        let raw = if is_dir { name.trim_end_matches(['/', '\\']) } else { name.as_str() };
        let rel = crate::fsutil::safe_relative_path(raw)
            .ok_or_else(|| "ERR_INVALID_ARCHIVE".to_string())?;
        declared_total = declared_total
            .checked_add(zip_file.size())
            .filter(|t| *t <= MAX_RESTORE_BYTES)
            .ok_or_else(|| "ERR_BACKUP_TOO_LARGE".to_string())?;
        plan.push((i, rel, is_dir, name));
    }

    fs::create_dir_all(&target_dir).map_err(io_err)?;

    // Pasul 2: snapshot de siguranță înainte de suprascriere. Dacă NU reușim să-l facem
    // (disc plin etc.), nu mai suprascriem nimic: fără plasa de siguranță, restore-ul e riscant.
    let has_existing_files = fs::read_dir(&target_dir)
        .map(|mut it| it.next().is_some())
        .unwrap_or(false);
    if has_existing_files {
        match create_backup_internal(game_id, save_path, Some(AUTO_LABEL.to_string())) {
            Ok(_) => prune_auto_snapshots(&backup_dir, Some(backup_id)),
            // Doar foldere goale: nu există nimic de protejat
            Err(e) if e == "ERR_SAVE_DIR_EMPTY" => {}
            Err(e) => return Err(e),
        }
    }

    // Datele de modificare originale (lipsesc la backup-urile mai vechi: atunci nu se restabilește nimic)
    let mtimes: HashMap<String, u64> = match archive.by_name(META_ENTRY) {
        Ok(mut meta_file) => {
            // Limită separată: metadatele sunt doar datele de modificare, nu au de ce să fie mari
            let mut buf = Vec::new();
            match (&mut meta_file).take(MAX_META_BYTES + 1).read_to_end(&mut buf) {
                Ok(n) if n as u64 <= MAX_META_BYTES => serde_json::from_slice(&buf).unwrap_or_default(),
                _ => HashMap::new(),
            }
        }
        Err(_) => HashMap::new(),
    };

    // Pasul 3: extragere. Folderele se creează fără să urmeze link-uri existente, iar totalul
    // scris e limitat din nou în timpul scrierii (dimensiunile declarate în zip pot minți).
    let mut remaining = MAX_RESTORE_BYTES;
    for (index, rel, is_dir, name) in plan {
        let mut zip_file = archive.by_index(index).map_err(io_err)?;
        if is_dir {
            crate::fsutil::create_dirs_no_follow(&target_dir, &rel)?;
            continue;
        }
        let parent = crate::fsutil::create_dirs_no_follow(
            &target_dir,
            rel.parent().unwrap_or_else(|| Path::new("")),
        )?;
        let file_name = rel
            .file_name()
            .ok_or_else(|| "ERR_INVALID_ARCHIVE".to_string())?
            .to_string_lossy()
            .to_string();
        let out_path = parent.join(&file_name);
        // Scriem lângă fișierul final și redenumim la sfârșit:
        //  - un disc plin / o eroare la jumătate nu mai lasă o salvare trunchiată (coruptă);
        //  - dacă în folder există un symlink cu același nume, rename îl înlocuiește, în loc ca
        //    scrierea să-l urmeze și să suprascrie un fișier din afara folderului de salvări.
        let tmp_path = parent.join(format!(".{}.nexusdeck-tmp", file_name));
        // Un fișier temporar rămas (sau un link pus în locul lui) e șters, apoi creat exclusiv
        if fs::symlink_metadata(&tmp_path).is_ok() {
            fs::remove_file(&tmp_path).map_err(io_err)?;
        }
        let write_result = (|| -> Result<(), String> {
            let mut out_file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)
                .map_err(io_err)?;
            let written = std::io::copy(&mut (&mut zip_file).take(remaining + 1), &mut out_file)
                .map_err(io_err)?;
            if written > remaining {
                return Err("ERR_BACKUP_TOO_LARGE".to_string());
            }
            remaining -= written;
            out_file.sync_all().map_err(io_err)?;
            // Altfel toate fișierele ar căpăta data restaurării, iar un joc care alege
            // "cea mai recentă salvare" după dată ar putea alege greșit.
            if let Some(secs) = mtimes.get(&name) {
                let _ = out_file.set_modified(UNIX_EPOCH + Duration::from_secs(*secs));
            }
            Ok(())
        })();
        if let Err(e) = write_result.and_then(|_| fs::rename(&tmp_path, &out_path).map_err(io_err)) {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }
    }

    Ok(())
}

pub async fn create_game_backup(
    game_id: String,
    save_path: String,
    label: Option<String>,
) -> Result<BackupEntry, String> {
    tokio::task::spawn_blocking(move || {
        let _guard = lock_backups();
        create_backup_internal(&game_id, &save_path, label)
    })
    .await
    .map_err(io_err)?
}

/// Backup automat înainte de lansare; păstrează doar ultimele `keep` (implicit 3).
/// Un folder de salvări gol sau lipsă nu e o eroare: jocul poate fi la prima pornire.
pub async fn auto_backup_before_launch(
    game_id: String,
    save_path: String,
    keep: Option<usize>,
) -> Result<Option<BackupEntry>, String> {
    tokio::task::spawn_blocking(move || {
        let _guard = lock_backups();
        let entry = match create_backup_internal(&game_id, &save_path, Some(LAUNCH_LABEL.to_string())) {
            Ok(e) => e,
            Err(e) if e == "ERR_SAVE_DIR_EMPTY" || e == "ERR_SAVE_DIR_MISSING" => return Ok(None),
            Err(e) => return Err(e),
        };
        let keep = keep.unwrap_or(DEFAULT_LAUNCH_KEEP).clamp(1, 20);
        let backup_dir = get_game_backup_dir(&game_id)?;
        prune_labeled(&backup_dir, LAUNCH_LABEL, keep, None);
        Ok(Some(entry))
    })
    .await
    .map_err(io_err)?
}

pub async fn list_game_backups(game_id: String) -> Result<Vec<BackupEntry>, String> {
    tokio::task::spawn_blocking(move || {
        // Doar listăm: nu creăm foldere goale pentru jocuri care nu au backup-uri
        let backup_dir = game_backup_dir_path(&game_id);
        if !backup_dir.exists() {
            return Ok(Vec::new());
        }

        let _guard = lock_backups();
        let mut manifest = read_manifest(&backup_dir);

        // Curăță automat intrările ale căror fișiere .zip au fost șterse manual de pe disc
        let before = manifest.entries.len();
        manifest
            .entries
            .retain(|e| backup_dir.join(&e.filename).exists());
        let mut changed = manifest.entries.len() != before;

        // Zip-uri fără intrare în manifest: copiate de mână sau sosite prin sincronizare
        // (Nextcloud, Syncthing) de pe alt PC, al cărui manifest l-a suprascris pe al nostru
        let known: std::collections::HashSet<String> =
            manifest.entries.iter().map(|e| e.filename.clone()).collect();
        let game_dir_name = backup_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if let Ok(dir) = fs::read_dir(&backup_dir) {
            for item in dir.flatten() {
                let name = item.file_name().to_string_lossy().to_string();
                if is_backup_zip_name(&name) && !known.contains(&name) {
                    if let Some(entry) = entry_from_zip(&item.path(), &game_dir_name) {
                        manifest.entries.push(entry);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            let _ = write_manifest(&backup_dir, &manifest);
        }

        manifest.entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(manifest.entries)
    })
    .await
    .map_err(io_err)?
}

pub async fn restore_game_backup(
    game_id: String,
    backup_id: String,
    save_path: String,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let _guard = lock_backups();
        restore_backup_internal(&game_id, &backup_id, &save_path)
    })
    .await
    .map_err(io_err)?
}

pub async fn delete_game_backup(game_id: String, backup_id: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let _guard = lock_backups();
        let backup_dir = get_game_backup_dir(&game_id)?;
        let mut manifest = read_manifest(&backup_dir);

        if let Some(pos) = manifest.entries.iter().position(|e| e.id == backup_id) {
            let entry = manifest.entries.remove(pos);
            let zip_path = backup_dir.join(&entry.filename);
            if zip_path.exists() {
                let _ = fs::remove_file(zip_path);
            }
            write_manifest(&backup_dir, &manifest)?;
        }

        Ok(())
    })
    .await
    .map_err(io_err)?
}

#[derive(Serialize)]
pub struct BackupFolderInfo {
    pub path: String,
    pub default_path: String,
    pub is_default: bool,
}

#[derive(Serialize)]
pub struct BackupFolderChange {
    pub info: BackupFolderInfo,
    /// Backup-uri mutate din folderul vechi
    pub moved: usize,
    /// Backup-uri rămase în folderul vechi (nu au putut fi mutate)
    pub left_behind: usize,
}

fn folder_info() -> BackupFolderInfo {
    let path = backups_root();
    let default_path = default_backups_root();
    BackupFolderInfo {
        is_default: path == default_path,
        path: path.to_string_lossy().to_string(),
        default_path: default_path.to_string_lossy().to_string(),
    }
}

fn canon(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Mută un fișier; între partiții diferite `rename` nu merge, așa că se copiază și apoi se șterge.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let tmp = to.with_extension("zip.part");
    fs::copy(from, &tmp).map_err(io_err)?;
    let same_size = fs::metadata(from).map(|m| m.len()).ok() == fs::metadata(&tmp).map(|m| m.len()).ok();
    if !same_size {
        let _ = fs::remove_file(&tmp);
        return Err("ERR_IO:copy size mismatch".into());
    }
    fs::rename(&tmp, to).map_err(io_err)?;
    fs::remove_file(from).map_err(io_err)
}

/// Mută backup-urile unui joc din `from` în `to` și unește manifestele (dacă `to` are deja
/// backup-uri, de exemplu de pe alt PC prin sincronizare, ele rămân). Întoarce (mutate, rămase).
fn merge_game_backups(from: &Path, to: &Path) -> (usize, usize) {
    if fs::create_dir_all(to).is_err() {
        let left = fs::read_dir(from)
            .map(|d| d.flatten().filter(|i| is_backup_zip_name(&i.file_name().to_string_lossy())).count())
            .unwrap_or(0);
        return (0, left);
    }
    let source = read_manifest(from);
    let mut target = read_manifest(to);
    let (mut moved, mut left) = (0, 0);
    if let Ok(dir) = fs::read_dir(from) {
        for item in dir.flatten() {
            let name = item.file_name().to_string_lossy().to_string();
            if !is_backup_zip_name(&name) {
                continue;
            }
            let dest = to.join(&name);
            if !dest.exists() && move_file(&item.path(), &dest).is_ok() {
                moved += 1;
            } else {
                left += 1;
            }
        }
    }
    let known: std::collections::HashSet<String> = target.entries.iter().map(|e| e.filename.clone()).collect();
    for entry in source.entries {
        if !known.contains(&entry.filename) && to.join(&entry.filename).exists() {
            target.entries.push(entry);
        }
    }
    target.entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    let _ = write_manifest(to, &target);
    if left == 0 {
        // Doar manifestul (și eventuale copii .corrupt) au mai rămas
        let _ = fs::remove_file(manifest_path(from));
        let _ = fs::remove_dir(from);
    }
    (moved, left)
}

fn change_backup_folder(requested: Option<String>) -> Result<BackupFolderChange, String> {
    let requested = requested.unwrap_or_default();
    let requested = requested.trim();
    let new_root = if requested.is_empty() { default_backups_root() } else { resolve_tilde(requested) };
    if !new_root.is_absolute() {
        return Err("ERR_BACKUP_DIR_INVALID".into());
    }
    let old_root = backups_root();
    fs::create_dir_all(&new_root).map_err(io_err)?;
    let (old_c, new_c) = (canon(&old_root), canon(&new_root));
    if old_c == new_c {
        return Ok(BackupFolderChange { info: folder_info(), moved: 0, left_behind: 0 });
    }
    // Un folder în celălalt ar amesteca folderele jocurilor cu folderul backup-urilor
    if new_c.starts_with(&old_c) || old_c.starts_with(&new_c) {
        return Err("ERR_BACKUP_DIR_NESTED".into());
    }
    let probe = new_root.join(".nexusdeck_write_test");
    fs::write(&probe, b"ok").map_err(|_| "ERR_BACKUP_DIR_NOT_WRITABLE".to_string())?;
    let _ = fs::remove_file(&probe);

    // Setarea se salvează prima: dacă mutarea se oprește la jumătate, backup-urile noi merg
    // deja în folderul nou, iar cele rămase în urmă sunt raportate.
    let stored = if new_c == canon(&default_backups_root()) { String::new() } else { new_root.to_string_lossy().to_string() };
    write_settings(&BackupSettings { dir: stored })?;

    let (mut moved, mut left_behind) = (0, 0);
    if let Ok(dir) = fs::read_dir(&old_root) {
        for item in dir.flatten() {
            if item.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let (m, l) = merge_game_backups(&item.path(), &new_root.join(item.file_name()));
                moved += m;
                left_behind += l;
            }
        }
    }
    if left_behind == 0 {
        let _ = fs::remove_dir(&old_root); // doar dacă a rămas gol
    }
    Ok(BackupFolderChange { info: folder_info(), moved, left_behind })
}

pub fn get_backup_folder() -> BackupFolderInfo {
    folder_info()
}

/// Schimbă folderul backup-urilor (gol = cel implicit) și mută acolo backup-urile existente.
pub async fn set_backup_folder(path: Option<String>) -> Result<BackupFolderChange, String> {
    tokio::task::spawn_blocking(move || {
        let _guard = lock_backups();
        change_backup_folder(path)
    })
    .await
    .map_err(io_err)?
}

/// Foldere create de Wine/Proton, de drivere sau de Windows însuși; nu sunt salvări de joc.
const IGNORED_SAVE_DIRS: &[&str] = &[
    "microsoft",
    "windows",
    "internet explorer",
    "common files",
    "temp",
    "cache",
    "crashdumps",
    "crashreports",
    "nvidia",
    "amd",
    "intel",
    "epic",
    "rockstar games",
    "steam",
    "directx",
    "wine",
    "mono",
    "gecko",
    "d3dscache",
    "mesa_shader_cache",
    "mesa_shader_cache_db",
    "dxvk-cache",
    "vkd3d-proton",
    "packages",
    "programs",
];

/// Foldere care conțin salvările MAI MULTOR jocuri: coborâm un nivel și evaluăm fiecare joc separat.
/// Altfel, "My Games" ar fi returnat ca folder de salvări, iar un restore ar suprascrie și alte jocuri.
const CONTAINER_SAVE_DIRS: &[&str] = &[
    "my games",
    "paradox interactive",
    "electronic arts",
    "ea games",
];

fn is_ignored_save_dir(name_lower: &str) -> bool {
    name_lower.starts_with('.') || IGNORED_SAVE_DIRS.contains(&name_lower)
}

/// Cel mai recent moment de modificare dintr-un folder (adâncime maximă 3, număr limitat de fișiere).
fn latest_modified(dir: &Path) -> Option<SystemTime> {
    WalkDir::new(dir)
        .max_depth(3)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .take(MAX_FILES_SCANNED)
        .filter_map(|e| e.metadata().ok()?.modified().ok())
        .max()
}

/// Folderul utilizatorului Windows dintr-un drive_c (primul în afară de Public / Default)
fn prefix_users(drive_c: &Path) -> Vec<PathBuf> {
    let Ok(users) = fs::read_dir(drive_c.join("users")) else { return Vec::new() };
    users
        .flatten()
        .filter(|u| {
            let n = u.file_name().to_string_lossy().to_lowercase();
            n != "public" && n != "default" && u.path().is_dir()
        })
        .map(|u| u.path())
        .collect()
}

/// Cât de bine se potrivește numele unui folder cu titlul jocului (0 = deloc)
fn title_score(folder: &str, title_norm: &str) -> u8 {
    let f = crate::savepaths::norm_title(folder);
    if f.len() < 3 || title_norm.len() < 3 {
        return 0;
    }
    if f == title_norm {
        3
    } else if title_norm.starts_with(&f) || f.starts_with(title_norm) {
        2
    } else if title_norm.contains(&f) || f.contains(title_norm) {
        1
    } else {
        0
    }
}

fn most_recent(dirs: Vec<PathBuf>) -> Option<PathBuf> {
    dirs.into_iter().filter_map(|p| Some((latest_modified(&p)?, p))).max_by_key(|(t, _)| *t).map(|(_, p)| p)
}

/// Caută folderul de salvări al unui joc:
/// 1) locațiile din manifestul Ludusavi (după ID-ul Steam sau titlu), în prefix sau în home;
/// 2) foldere din prefix / home care au numele jocului;
/// 3) în prefixul propriu al jocului, folderul modificat cel mai recent.
pub async fn detect_game_save_path(
    wine_prefix: Option<String>,
    steam_app_id: Option<String>,
    system: Option<String>,
    emulator: Option<String>,
    title: Option<String>,
    exe_path: Option<String>,
) -> Result<Option<String>, String> {
    // Joc emulat: folderul de salvări al emulatorului (comun tuturor jocurilor lui)
    if let Some(system) = system.filter(|s| !s.trim().is_empty()) {
        return tokio::task::spawn_blocking(move || {
            Ok(crate::emulation::emulator_save_dir(&system, emulator.as_deref()).map(|p| p.to_string_lossy().to_string()))
        })
        .await
        .map_err(io_err)?;
    }
    let manifest = crate::savepaths::ensure_manifest().await;
    tokio::task::spawn_blocking(move || {
        let home = dirs::home_dir();
        let title = title.unwrap_or_default();
        let title_norm = crate::savepaths::norm_title(&title);
        let steam_id = steam_app_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()));
        let mut prefix_roots: Vec<PathBuf> = Vec::new();

        if let Some(ref raw_pfx) = wine_prefix {
            if !raw_pfx.trim().is_empty() {
                let p = resolve_tilde(raw_pfx);
                if p.join("pfx/drive_c").exists() {
                    prefix_roots.push(p.join("pfx/drive_c"));
                } else if p.join("drive_c").exists() {
                    prefix_roots.push(p.join("drive_c"));
                }
            }
        }

        // Joc Steam fără wine_prefix explicit: compatdata/<app_id> (instalare nativă, ~/.steam sau Flatpak)
        if prefix_roots.is_empty() {
            if let (Some(app_id), Some(h)) = (&steam_id, &home) {
                for root in crate::steam::steam_roots(&h.to_string_lossy()) {
                    let drive_c = root.join("steamapps/compatdata").join(app_id).join("pfx/drive_c");
                    if drive_c.exists() {
                        prefix_roots.push(drive_c);
                        break;
                    }
                }
            }
        }

        // (folderul utilizatorului Windows, drive_c) în care se caută
        #[allow(unused_mut)]
        let mut win_users: Vec<(PathBuf, PathBuf)> = prefix_roots.iter().flat_map(|c| prefix_users(c).into_iter().map(move |u| (u, c.clone()))).collect();
        #[cfg(windows)]
        if let Some(h) = &home {
            let drive = std::env::var("SystemDrive").map(|d| PathBuf::from(format!("{d}\\"))).unwrap_or_else(|_| PathBuf::from("C:\\"));
            win_users.push((h.clone(), drive));
        }
        let native_linux = cfg!(target_os = "linux") && prefix_roots.is_empty();

        // 1) Manifestul Ludusavi
        let entry = manifest
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|text| crate::savepaths::find_entry(&text, &title, steam_id.as_deref()));
        if let Some(entry) = &entry {
            let install_dir = crate::savepaths::guess_install_dir(entry, exe_path.as_deref(), home.as_deref());
            let mut found: Vec<PathBuf> = Vec::new();
            for (user, drive_c) in &win_users {
                let ctx = crate::savepaths::SaveContext {
                    os: "windows",
                    win_user: Some(user.clone()),
                    drive_c: Some(drive_c.clone()),
                    home: None,
                    install_dir: install_dir.clone(),
                    steam_id: steam_id.clone(),
                };
                found.extend(crate::savepaths::resolve_dirs(entry, &ctx));
            }
            if native_linux {
                let ctx = crate::savepaths::SaveContext {
                    os: "linux",
                    win_user: None,
                    drive_c: None,
                    home: home.clone(),
                    install_dir: install_dir.clone(),
                    steam_id: steam_id.clone(),
                };
                found.extend(crate::savepaths::resolve_dirs(entry, &ctx));
            }
            if let Some(p) = most_recent(found) {
                return Ok(Some(p.to_string_lossy().to_string()));
            }
        }

        // 2) Adunăm folderele candidate
        let mut candidates: Vec<PathBuf> = Vec::new();
        for (uroot, _) in &win_users {
            let search_bases = [
                uroot.join("Documents"),
                uroot.join("Saved Games"),
                uroot.join("AppData/Local"),
                uroot.join("AppData/LocalLow"),
                uroot.join("AppData/Roaming"),
            ];
            for base in search_bases.iter() {
                push_candidates(base, 0, &mut candidates);
            }
        }
        if native_linux {
            if let Some(h) = &home {
                for base in [h.join(".local/share"), h.join(".config"), h.join(".config/unity3d"), h.join("Documents")] {
                    push_candidates(&base, 0, &mut candidates);
                }
            }
        }

        // Folderele cu numele jocului au prioritate (cel mai bun scor, apoi cel mai recent);
        // în unity3d / AppData numele e adesea <companie>/<joc>, deci se verifică și un nivel mai jos
        let mut named: Vec<(u8, PathBuf)> = Vec::new();
        for c in &candidates {
            let name = c.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let s = title_score(&name, &title_norm);
            if s > 0 {
                named.push((s, c.clone()));
            } else if let Ok(children) = fs::read_dir(c) {
                for ch in children.flatten().filter(|e| e.path().is_dir()) {
                    let s = title_score(&ch.file_name().to_string_lossy(), &title_norm);
                    if s >= 2 {
                        named.push((s, ch.path()));
                    }
                }
            }
        }
        if let Some(best) = named.iter().map(|(s, _)| *s).max() {
            let top: Vec<PathBuf> = named.into_iter().filter(|(s, _)| *s == best).map(|(_, p)| p).collect();
            if let Some(p) = most_recent(top) {
                return Ok(Some(p.to_string_lossy().to_string()));
            }
        }

        // 3) Fără nume potrivit: în prefix, folderul modificat cel mai recent (ca înainte);
        //    în home-ul Linux sau pe Windows asta ar alege la întâmplare, deci nu
        if prefix_roots.is_empty() {
            return Ok(None);
        }
        Ok(most_recent(candidates).map(|p| p.to_string_lossy().to_string()))
    })
    .await
    .map_err(io_err)?
}

/// Subfolderele unui folder de bază (în containerele de tip "My Games", un nivel mai jos)
fn push_candidates(base: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(base) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name_lower = entry.file_name().to_string_lossy().to_lowercase();
        if is_ignored_save_dir(&name_lower) {
            continue;
        }
        if depth == 0 && CONTAINER_SAVE_DIRS.contains(&name_lower.as_str()) {
            push_candidates(&path, 1, out);
        } else {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nexusdeck_bkp_test_{}_{}", tag, new_backup_id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_zip(dir: &Path, id: &str) {
        let src = dir.join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("save.dat"), b"data").unwrap();
        let files = collect_backup_files(&src).unwrap();
        write_zip(&dir.join(format!("{}.zip", id)), &files).unwrap();
    }

    #[test]
    fn corrupt_manifest_is_rebuilt_from_zips() {
        let dir = temp_dir("manifest");
        make_zip(&dir, "bkp_1_0");
        make_zip(&dir, "bkp_2_1");
        fs::write(manifest_path(&dir), b"{ not json").unwrap();
        let m = read_manifest(&dir);
        assert_eq!(m.entries.len(), 2);
        assert!(m.entries.iter().all(|e| e.file_count == 1));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_keeps_backup_being_restored() {
        let dir = temp_dir("prune");
        let mut entries = Vec::new();
        for i in 0..7u64 {
            let id = format!("bkp_{}_0", i);
            make_zip(&dir, &id);
            entries.push(BackupEntry {
                id: id.clone(),
                game_id: "g".into(),
                filename: format!("{}.zip", id),
                label: AUTO_LABEL.into(),
                created_at: i,
                size_bytes: 1,
                file_count: 1,
            });
        }
        write_manifest(&dir, &BackupManifest { entries }).unwrap();
        prune_auto_snapshots(&dir, Some("bkp_0_0")); // cel mai vechi
        let ids: Vec<String> = read_manifest(&dir).entries.into_iter().map(|e| e.id).collect();
        assert!(ids.contains(&"bkp_0_0".to_string()));
        assert_eq!(ids.len(), MAX_AUTO_SNAPSHOTS + 1);
        assert!(dir.join("bkp_0_0.zip").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn merge_keeps_backups_from_both_folders() {
        let root = temp_dir("merge");
        let (from, to) = (root.join("old/game"), root.join("new/game"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&to).unwrap();
        make_zip(&from, "bkp_1_0");
        make_zip(&to, "bkp_2_0"); // de pe alt PC
        let mut m = read_manifest(&from);
        m.entries[0].label = "Chapter 3".into();
        write_manifest(&from, &m).unwrap();

        let (moved, left) = merge_game_backups(&from, &to);
        assert_eq!((moved, left), (1, 0));
        assert!(!from.join("bkp_1_0.zip").exists());
        assert!(!manifest_path(&from).exists());
        let merged = read_manifest(&to);
        assert_eq!(merged.entries.len(), 2);
        assert!(merged.entries.iter().any(|e| e.id == "bkp_1_0" && e.label == "Chapter 3"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(unix)]
    fn restore_roundtrip_replaces_symlink_instead_of_following_it() {
        let root = temp_dir("roundtrip");
        // Backup-urile ajung în $XDG_CONFIG_HOME/nexusdeck/backups (doar acest test îl folosește)
        std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
        let saves = root.join("saves");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("slot1.sav"), b"original").unwrap();

        let entry = create_backup_internal("game_rt", saves.to_str().unwrap(), None).unwrap();
        // Primul backup al jocului: o singură intrare în manifest (nu două)
        assert_eq!(read_manifest(&game_backup_dir_path("game_rt")).entries.len(), 1);

        // Între timp salvarea devine un symlink spre un fișier din afara folderului
        let outside = root.join("outside.txt");
        fs::write(&outside, b"must stay intact").unwrap();
        fs::remove_file(saves.join("slot1.sav")).unwrap();
        std::os::unix::fs::symlink(&outside, saves.join("slot1.sav")).unwrap();

        restore_backup_internal("game_rt", &entry.id, saves.to_str().unwrap()).unwrap();

        assert_eq!(fs::read(saves.join("slot1.sav")).unwrap(), b"original");
        assert!(!fs::symlink_metadata(saves.join("slot1.sav")).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&outside).unwrap(), b"must stay intact");
        // nu rămân fișiere temporare
        assert!(fs::read_dir(&saves).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains("nexusdeck-tmp")));

        // Un folder-părinte devenit symlink spre exterior: restaurarea refuză, exteriorul rămâne neatins
        fs::create_dir_all(saves.join("sub")).unwrap();
        fs::write(saves.join("sub/slot2.sav"), b"nested").unwrap();
        let nested = create_backup_internal("game_rt", saves.to_str().unwrap(), None).unwrap();
        let outside_dir = root.join("outside_dir");
        fs::create_dir_all(&outside_dir).unwrap();
        fs::remove_dir_all(saves.join("sub")).unwrap();
        std::os::unix::fs::symlink(&outside_dir, saves.join("sub")).unwrap();
        let err = restore_backup_internal("game_rt", &nested.id, saves.to_str().unwrap()).unwrap_err();
        assert_eq!(err, "ERR_UNSAFE_PATH");
        assert_eq!(fs::read_dir(&outside_dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_drops_entries_with_unsafe_file_names() {
        assert!(is_plain_file_name("bkp_1_0.zip"));
        for bad in ["../x.zip", "..\\x.zip", "a/b.zip", "C:x.zip", "", ".."] {
            assert!(!is_plain_file_name(bad), "{bad:?}");
        }
    }
}
