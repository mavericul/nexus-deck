//! Locațiile salvărilor din manifestul Ludusavi (adunate de pe PCGamingWiki), pentru
//! detectarea automată a folderului de salvări al unui joc.
//!
//! Manifestul (~17 MB, ~2.5 MB comprimat) se descarcă la nevoie și se păstrează 14 zile în
//! cache. E citit rând cu rând, fără o bibliotecă YAML: structura lui e fixă.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const MANIFEST_URL: &str = "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/master/data/manifest.yaml";
const MANIFEST_TTL: Duration = Duration::from_secs(14 * 86_400);

/// Un fișier (sau un tipar) din manifest, cu etichetele și condițiile lui
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ManifestFile {
    pub path: String,
    pub tags: Vec<String>,
    /// (os, store) pentru fiecare condiție `when`; gol = oricând
    pub when: Vec<(Option<String>, Option<String>)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ManifestEntry {
    pub name: String,
    pub files: Vec<ManifestFile>,
    pub install_dirs: Vec<String>,
    pub steam_id: Option<String>,
}

impl ManifestFile {
    /// Fișierul se aplică pe sistemul dat (`windows` / `linux`), fără variantele Microsoft Store
    fn applies_to(&self, os: &str) -> bool {
        if self.when.is_empty() {
            return true;
        }
        self.when.iter().any(|(o, s)| o.as_deref().map_or(true, |o| o == os) && s.as_deref() != Some("microsoft"))
    }
}

fn manifest_path() -> PathBuf {
    let mut p = dirs::cache_dir().unwrap_or_else(|| PathBuf::from("."));
    p.push("nexusdeck");
    p.push("ludusavi-manifest.yaml");
    p
}

/// Manifestul din cache, descărcat din nou dacă lipsește sau e mai vechi de 14 zile.
/// Fără rețea se folosește copia veche, dacă există.
pub async fn ensure_manifest() -> Option<PathBuf> {
    let path = manifest_path();
    let fresh = fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < MANIFEST_TTL);
    if fresh {
        return Some(path);
    }
    match download_manifest(&path).await {
        Ok(()) => Some(path),
        Err(e) => {
            eprintln!("ludusavi manifest: {e}");
            path.exists().then_some(path)
        }
    }
}

async fn download_manifest(path: &Path) -> Result<(), String> {
    use std::io::Read;
    let resp = crate::http::client()
        .get(MANIFEST_URL)
        .header("Accept-Encoding", "gzip")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let gz = resp.headers().get("content-encoding").and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains("gzip"));
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    let text = if gz {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..]).read_to_end(&mut out).map_err(|e| e.to_string())?;
        out
    } else {
        bytes.to_vec()
    };
    if !text.starts_with(b"---") {
        return Err("unexpected manifest content".into());
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("yaml.part");
    fs::write(&tmp, &text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Cheia unei linii `cheie:` (cu ghilimele duble sau simple, sau fără)
fn parse_key(s: &str) -> Option<String> {
    let s = s.trim_end();
    let body = s.strip_suffix(':').or_else(|| s.strip_suffix(": {}"))?;
    if body.starts_with('"') {
        serde_json::from_str::<String>(body).ok()
    } else if let Some(inner) = body.strip_prefix('\'').and_then(|b| b.strip_suffix('\'')) {
        Some(inner.replace("''", "'"))
    } else {
        Some(body.to_string())
    }
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.starts_with('"') {
        serde_json::from_str::<String>(s).unwrap_or_else(|_| s.trim_matches('"').to_string())
    } else {
        s.trim_matches('\'').to_string()
    }
}

/// Titlul redus la litere și cifre, pentru comparații
pub fn norm_title(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Caută jocul în manifest: întâi după ID-ul Steam, apoi după titlu
pub fn find_entry(text: &str, title: &str, steam_id: Option<&str>) -> Option<ManifestEntry> {
    let want = norm_title(title);
    let steam_id = steam_id.map(str::trim).filter(|s| !s.is_empty());
    let mut by_title: Option<ManifestEntry> = None;
    let mut cur: Option<ManifestEntry> = None;
    // Secțiunea de nivel 2 în care suntem (files, installDir, steam, ...)
    let mut section = String::new();
    let mut file: Option<ManifestFile> = None;
    let mut sub = String::new();

    let finish = |e: Option<ManifestEntry>, f: Option<ManifestFile>, by_title: &mut Option<ManifestEntry>| -> Option<ManifestEntry> {
        let mut e = e?;
        if let Some(f) = f {
            e.files.push(f);
        }
        if steam_id.is_some() && e.steam_id.as_deref() == steam_id {
            return Some(e);
        }
        if by_title.is_none() && !want.is_empty() && norm_title(&e.name) == want {
            *by_title = Some(e);
        }
        None
    };

    for line in text.lines() {
        let indent = line.len() - line.trim_start().len();
        let t = line.trim();
        if t.is_empty() || t == "---" || t.starts_with('#') {
            continue;
        }
        if indent == 0 {
            if let Some(hit) = finish(cur.take(), file.take(), &mut by_title) {
                return Some(hit);
            }
            cur = parse_key(t).map(|name| ManifestEntry { name, ..Default::default() });
            section.clear();
            continue;
        }
        let Some(e) = cur.as_mut() else { continue };
        match indent {
            2 => {
                if let Some(f) = file.take() {
                    e.files.push(f);
                }
                section = parse_key(t).unwrap_or_default();
            }
            4 => match section.as_str() {
                "files" => {
                    if let Some(f) = file.take() {
                        e.files.push(f);
                    }
                    file = parse_key(t).map(|path| ManifestFile { path, ..Default::default() });
                }
                "installDir" => {
                    if let Some(k) = parse_key(t) {
                        e.install_dirs.push(k);
                    }
                }
                "steam" => {
                    if let Some(v) = t.strip_prefix("id:") {
                        e.steam_id = Some(unquote(v));
                    }
                }
                _ => {}
            },
            6 if section == "files" => sub = parse_key(t).unwrap_or_default(),
            8 | 10 if section == "files" => {
                let Some(f) = file.as_mut() else { continue };
                let item = t.strip_prefix("- ");
                if sub == "tags" {
                    if let Some(tag) = item {
                        f.tags.push(unquote(tag));
                    }
                } else if sub == "when" {
                    let kv = item.unwrap_or(t);
                    if item.is_some() {
                        f.when.push((None, None));
                    }
                    if let (Some(last), Some((k, v))) = (f.when.last_mut(), kv.split_once(':')) {
                        match k.trim() {
                            "os" => last.0 = Some(unquote(v)),
                            "store" => last.1 = Some(unquote(v)),
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    finish(cur.take(), file.take(), &mut by_title).or(by_title)
}

/// Unde se rezolvă tiparele dintr-un manifest
pub struct SaveContext {
    /// `windows` sau `linux`
    pub os: &'static str,
    /// Folderul utilizatorului Windows (în prefixul Wine sau cel real)
    pub win_user: Option<PathBuf>,
    /// drive_c al prefixului (sau C:\ pe Windows)
    pub drive_c: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub install_dir: Option<PathBuf>,
    pub steam_id: Option<String>,
}

fn glob_match(pat: &str, name: &str, ci: bool) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = if ci {
        (pat.to_lowercase().chars().collect(), name.to_lowercase().chars().collect())
    } else {
        (pat.chars().collect(), name.chars().collect())
    };
    // Potrivire cu * și ? (backtracking simplu)
    let (mut pi, mut ni, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Toate căile existente care se potrivesc cu `parts`, pornind din `base`
fn expand(base: &Path, parts: &[&str], ci: bool, out: &mut Vec<PathBuf>) {
    if out.len() > 50 {
        return;
    }
    let Some((first, rest)) = parts.split_first() else {
        out.push(base.to_path_buf());
        return;
    };
    if first.is_empty() || *first == "." {
        return expand(base, rest, ci, out);
    }
    let wild = first.contains(['*', '?']);
    let direct = base.join(first);
    if !wild && direct.exists() {
        return expand(&direct, rest, ci, out);
    }
    if !wild && !ci {
        return;
    }
    let Ok(entries) = fs::read_dir(base) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if glob_match(first, &name, ci) {
            expand(&e.path(), rest, ci, out);
        }
    }
}

/// Înlocuiește marcajele `<...>` din calea din manifest; `None` dacă unul nu se poate rezolva
fn substitute(path: &str, ctx: &SaveContext) -> Option<(PathBuf, String)> {
    let p = path.replace('\\', "/");
    let (tag, rest) = if p.starts_with('<') { p.split_once('>').map(|(t, r)| (&t[1..], r))? } else { return None };
    let u = ctx.win_user.as_ref();
    let base: PathBuf = match (ctx.os, tag) {
        (_, "base") => ctx.install_dir.clone()?,
        (_, "root") => {
            // <root>/<game> = folderul jocului
            let r = rest.strip_prefix("/<game>")?;
            return Some((ctx.install_dir.clone()?, r.to_string()));
        }
        ("windows", "home") => u?.clone(),
        ("windows", "winAppData") => u?.join("AppData/Roaming"),
        ("windows", "winLocalAppData") => u?.join("AppData/Local"),
        ("windows", "winLocalAppDataLow") => u?.join("AppData/LocalLow"),
        ("windows", "winDocuments") => u?.join("Documents"),
        ("windows", "winPublic") => ctx.drive_c.as_ref()?.join("users/Public"),
        ("windows", "winProgramData") => ctx.drive_c.as_ref()?.join("ProgramData"),
        ("windows", "winDir") => ctx.drive_c.as_ref()?.join("windows"),
        ("linux", "home") => ctx.home.clone()?,
        ("linux", "xdgData") => ctx.home.as_ref()?.join(".local/share"),
        ("linux", "xdgConfig") => ctx.home.as_ref()?.join(".config"),
        _ => return None,
    };
    let user = u.and_then(|u| u.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let rest = rest
        .replace("<storeUserId>", "*")
        .replace("<osUserName>", if user.is_empty() { "*" } else { &user })
        .replace("<storeGameId>", ctx.steam_id.as_deref().unwrap_or("*"));
    if rest.contains('<') || rest.contains('{') {
        return None;
    }
    Some((base, rest))
}

/// Folderele generice în care nu se face niciodată backup întreg
fn too_generic(dir: &Path, ctx: &SaveContext) -> bool {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(u) = &ctx.win_user {
        for s in ["", "AppData", "AppData/Roaming", "AppData/Local", "AppData/LocalLow", "Documents", "Documents/My Games", "Saved Games"] {
            roots.push(u.join(s));
        }
    }
    if let Some(h) = &ctx.home {
        for s in ["", ".local", ".local/share", ".config", "Documents"] {
            roots.push(h.join(s));
        }
    }
    if let Some(i) = &ctx.install_dir {
        roots.push(i.clone());
    }
    if let Some(c) = &ctx.drive_c {
        roots.push(c.clone());
    }
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches('/').to_lowercase();
    let d = norm(dir);
    roots.iter().any(|r| norm(r) == d)
}

/// Folderele de salvări ale jocului, după manifest (cele cu eticheta `save`, altfel toate)
pub fn resolve_dirs(entry: &ManifestEntry, ctx: &SaveContext) -> Vec<PathBuf> {
    let files: Vec<&ManifestFile> = entry.files.iter().filter(|f| f.applies_to(ctx.os)).collect();
    let saves: Vec<&ManifestFile> = files.iter().copied().filter(|f| f.tags.iter().any(|t| t == "save")).collect();
    let chosen = if saves.is_empty() { files } else { saves };
    let ci = ctx.os == "windows";
    let mut dirs: Vec<PathBuf> = Vec::new();
    for f in chosen {
        let Some((base, rest)) = substitute(&f.path, ctx) else { continue };
        if !base.is_dir() {
            continue;
        }
        let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
        let mut found = Vec::new();
        expand(&base, &parts, ci, &mut found);
        for p in found {
            let dir = if p.is_dir() { p } else { p.parent().map(Path::to_path_buf).unwrap_or(p) };
            if !too_generic(&dir, ctx) && !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    // Un folder care le conține pe altele le acoperă
    let all = dirs.clone();
    dirs.retain(|d| !all.iter().any(|o| o != d && d.starts_with(o)));
    dirs
}

/// Folderul jocului: un părinte al executabilului cu numele din `installDir`, altfel steamapps/common
pub fn guess_install_dir(entry: &ManifestEntry, exe_path: Option<&str>, home: Option<&Path>) -> Option<PathBuf> {
    let names: Vec<String> = entry.install_dirs.iter().map(|n| n.to_lowercase()).collect();
    if let Some(exe) = exe_path.filter(|e| !e.contains("://")) {
        for a in Path::new(exe).ancestors().skip(1) {
            if a.file_name().is_some_and(|n| names.contains(&n.to_string_lossy().to_lowercase())) {
                return Some(a.to_path_buf());
            }
        }
    }
    let home = home?;
    for root in crate::steam::steam_roots(&home.to_string_lossy()) {
        for n in &entry.install_dirs {
            let p = root.join("steamapps/common").join(n);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"---
"! That Bastard":
  installDir:
    "! That Bastard": {}
  steam:
    id: 449940
Hades II:
  cloud:
    steam: true
  files:
    "<home>/Saved Games/Hades II/GlobalSettingsWin.sjson":
      tags:
        - config
      when:
        - os: windows
    "<home>/Saved Games/Hades II/Profile*.sav":
      tags:
        - save
      when:
        - os: windows
    "<winLocalAppData>/Packages/Hades/wgs":
      tags:
        - save
      when:
        - os: windows
          store: microsoft
    <xdgData>/HadesLinux/saves:
      tags:
        - save
      when:
        - bit: 64
          os: linux
  installDir:
    Hades II: {}
  steam:
    id: 1145350
'Tom''s Game':
  steam:
    id: "5"
"#;

    #[test]
    fn parses_entries() {
        let e = find_entry(SAMPLE, "Whatever", Some("1145350")).unwrap();
        assert_eq!(e.name, "Hades II");
        assert_eq!(e.files.len(), 4);
        assert_eq!(e.files[1].tags, vec!["save"]);
        assert_eq!(e.files[2].when, vec![(Some("windows".into()), Some("microsoft".into()))]);
        assert_eq!(e.files[3].when, vec![(Some("linux".into()), None)]);
        assert_eq!(e.install_dirs, vec!["Hades II"]);
        assert_eq!(find_entry(SAMPLE, "HADES II™", None).unwrap().name, "Hades II");
        assert_eq!(find_entry(SAMPLE, "Tom's Game", None).unwrap().steam_id.as_deref(), Some("5"));
        assert!(find_entry(SAMPLE, "Nope", Some("1")).is_none());
    }

    #[test]
    fn globbing() {
        assert!(glob_match("Profile*.sav", "Profile1.sav", false));
        assert!(glob_match("profile*.SAV", "Profile1.sav", true));
        assert!(!glob_match("Profile*.sav", "Global.sjson", false));
        assert!(glob_match("*", "anything", false));
        assert!(glob_match("a?c", "abc", false));
    }

    #[test]
    fn resolves_in_prefix() {
        let root = std::env::temp_dir().join(format!("nd_savepaths_{}", std::process::id()));
        let user = root.join("drive_c/users/steamuser");
        let saves = user.join("Saved Games/Hades II");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("Profile1.sav"), b"x").unwrap();
        let entry = find_entry(SAMPLE, "Hades II", None).unwrap();
        let ctx = SaveContext {
            os: "windows",
            win_user: Some(user.clone()),
            drive_c: Some(root.join("drive_c")),
            home: None,
            install_dir: None,
            steam_id: None,
        };
        assert_eq!(resolve_dirs(&entry, &ctx), vec![saves.clone()]);
        // Nume cu alt caz în prefix
        fs::remove_dir_all(user.join("Saved Games")).unwrap();
        let other = user.join("saved games/hades ii");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("profile2.sav"), b"x").unwrap();
        assert_eq!(resolve_dirs(&entry, &ctx), vec![other]);
        let _ = fs::remove_dir_all(&root);
    }

    /// Rulează cu `cargo test -p nexusdeck-core live_manifest -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_manifest() {
        let path = crate::events::block_on(ensure_manifest()).expect("manifest");
        let text = fs::read_to_string(path).unwrap();
        let t = std::time::Instant::now();
        let e = find_entry(&text, "Hades II", Some("1145350")).unwrap();
        println!("{} in {:?}: {:?}", e.name, t.elapsed(), e.files);
        let e = find_entry(&text, "Pro Evolution Soccer 2010", None);
        println!("PES: {e:?}");
    }
}
