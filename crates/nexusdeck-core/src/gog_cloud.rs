//! Salvările GOG în cloud (ca GOG Galaxy / Heroic): înainte de lansare se descarcă fișierele mai noi
//! din cloud, după închiderea jocului se urcă cele mai noi de pe disc.
//!
//! Pașii: credențialele jocului (clientId/clientSecret din manifestul build-ului), un token pentru joc
//! obținut cu refresh token-ul utilizatorului, locurile salvărilor din configurația GOG Galaxy a jocului,
//! apoi comparația fișier cu fișier (MD5 și data modificării) cu `cloudstorage.gog.com`.

use crate::epic_cloud::SyncOutcome;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};

const STORAGE: &str = "https://cloudstorage.gog.com/v1";

/// Ce trebuie știut despre joc ca să-i sincronizăm salvările
pub struct CloudGame {
    pub product_id: String,
    pub install_path: PathBuf,
    /// Linux: prefixul Wine al jocului (salvările jocurilor de Windows stau în el)
    pub wine_prefix: Option<PathBuf>,
}

// -----------------------------------------------------------------------------
// CREDENȚIALE ȘI LOCURI
// -----------------------------------------------------------------------------

fn creds_cache() -> &'static Mutex<HashMap<String, (String, String)>> {
    static CACHE: std::sync::OnceLock<Mutex<HashMap<String, (String, String)>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// (clientId, clientSecret) ale jocului, din manifestul celui mai nou build de Windows
async fn game_credentials(client: &reqwest::Client, product_id: &str) -> Result<(String, String), String> {
    if let Some(c) = creds_cache().lock().unwrap_or_else(|e| e.into_inner()).get(product_id) {
        return Ok(c.clone());
    }
    let builds: serde_json::Value = client
        .get(format!("https://content-system.gog.com/products/{}/os/windows/builds", product_id))
        .query(&[("generation", "2")])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let link = builds["items"][0]["link"].as_str().ok_or("Jocul nu are un build GOG Galaxy (fără salvări în cloud).")?;
    let raw = client.get(link).send().await.map_err(|e| e.to_string())?.bytes().await.map_err(|e| e.to_string())?;
    // Manifestele v2 sunt comprimate zlib
    let mut text = String::new();
    if flate2::read::ZlibDecoder::new(&raw[..]).read_to_string(&mut text).is_err() {
        text = String::from_utf8_lossy(&raw).to_string();
    }
    let manifest: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let id = manifest["clientId"].as_str().ok_or("Manifest fără clientId.")?.to_string();
    let secret = manifest["clientSecret"].as_str().ok_or("Manifest fără clientSecret.")?.to_string();
    creds_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(product_id.to_string(), (id.clone(), secret.clone()));
    Ok((id, secret))
}

/// Locurile salvărilor pe Windows: (nume, cale cu `<?...?>`). `None`: jocul nu are salvări în cloud.
async fn save_locations(client: &reqwest::Client, client_id: &str) -> Result<Option<Vec<(String, String)>>, String> {
    let cfg: serde_json::Value = client
        .get(format!("https://remote-config.gog.com/components/galaxy_client/clients/{}", client_id))
        .query(&[("component_version", "2.0.45")])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let cloud = &cfg["content"]["Windows"]["cloudStorage"];
    if cloud["enabled"].as_bool() != Some(true) {
        return Ok(None);
    }
    let mut out: Vec<(String, String)> = cloud["locations"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|l| Some((l["name"].as_str()?.to_string(), l["location"].as_str()?.to_string())))
        .collect();
    if out.is_empty() {
        // Locul implicit al SDK-ului GOG Galaxy
        out.push((
            "__default".into(),
            format!("<?APPLICATION_DATA_LOCAL?>/GOG.com/Galaxy/Applications/{}/Storage/Shared/Files", client_id),
        ));
    }
    Ok(Some(out))
}

/// Folderul utilizatorului din prefix: `steamuser` (prefixuri Proton), apoi utilizatorul curent
fn prefix_user_dir(prefix: &Path) -> Option<PathBuf> {
    let users = prefix.join("drive_c/users");
    let steam = users.join("steamuser");
    if steam.is_dir() {
        return Some(steam);
    }
    if let Ok(user) = std::env::var("USER") {
        let d = users.join(user);
        if d.is_dir() {
            return Some(d);
        }
    }
    fs::read_dir(&users).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.is_dir() && p.file_name().map(|n| n != "Public" && n != "public").unwrap_or(false)
    })
}

/// Calea reală a unui loc GOG (`<?DOCUMENTS?>\The Witcher\saves`)
pub fn resolve_location(location: &str, game: &CloudGame) -> Option<PathBuf> {
    let loc = location.replace('\\', "/");
    let (base, rest): (PathBuf, &str) = if let Some(r) = loc.strip_prefix("<?INSTALL?>") {
        (game.install_path.clone(), r)
    } else {
        let end = loc.find("?>")?;
        let var = &loc[2..end];
        let rest = &loc[end + 2..];
        let base = match &game.wine_prefix {
            Some(prefix) => {
                let user = prefix_user_dir(prefix)?;
                match var {
                    "DOCUMENTS" => user.join("Documents"),
                    "SAVED_GAMES" => user.join("Saved Games"),
                    "APPLICATION_DATA_LOCAL" => user.join("AppData/Local"),
                    "APPLICATION_DATA_LOCAL_LOW" => user.join("AppData/LocalLow"),
                    "APPLICATION_DATA_ROAMING" => user.join("AppData/Roaming"),
                    _ => return None,
                }
            }
            None => {
                let home = dirs::home_dir()?;
                match var {
                    "DOCUMENTS" => dirs::document_dir().unwrap_or_else(|| home.join("Documents")),
                    "SAVED_GAMES" => home.join("Saved Games"),
                    "APPLICATION_DATA_LOCAL" => dirs::data_local_dir()?,
                    "APPLICATION_DATA_LOCAL_LOW" => dirs::data_local_dir()?.parent()?.join("LocalLow"),
                    "APPLICATION_DATA_ROAMING" => dirs::data_dir()?,
                    _ => return None,
                }
            }
        };
        (base, rest)
    };
    let rest = rest.trim_start_matches(['/', '\\']);
    // Fără ieșiri din folder (`..`, cu oricare separator) și fără căi absolute/litere de unitate,
    // care la `join` ar înlocui complet folderul de bază
    if rest.contains(':')
        || rest.split(['/', '\\']).any(|p| p.starts_with("..") && p.trim_matches(['.', ' ']).is_empty())
    {
        return None;
    }
    Some(if rest.is_empty() { base } else { base.join(rest) })
}

// -----------------------------------------------------------------------------
// SINCRONIZARE
// -----------------------------------------------------------------------------

struct RemoteFile {
    hash: String,
    modified: u64,
}

struct LocalFile {
    path: PathBuf,
    hash: String,
    modified: u64,
}

fn local_files(dir: &Path, prefix: &str) -> HashMap<String, LocalFile> {
    let mut out = HashMap::new();
    if !dir.is_dir() {
        return out;
    }
    for entry in walkdir::WalkDir::new(dir).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(dir) else { continue };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let Ok(data) = fs::read(entry.path()) else { continue };
        let modified = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        out.insert(
            format!("{}/{}", prefix, rel),
            LocalFile { path: entry.path().to_path_buf(), hash: md5_hex(&data), modified },
        );
    }
    out
}

async fn remote_files(client: &reqwest::Client, base: &str, token: &str) -> Result<HashMap<String, RemoteFile>, String> {
    let resp = client
        .get(base)
        .bearer_auth(token)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(HashMap::new());
    }
    if !resp.status().is_success() {
        return Err(format!("cloudul GOG a răspuns HTTP {}", resp.status()));
    }
    let list: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(list
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|f| {
            Some((
                f["name"].as_str()?.to_string(),
                RemoteFile {
                    hash: f["hash"].as_str().unwrap_or("").to_string(),
                    modified: f["last_modified"].as_str().and_then(parse_rfc3339).unwrap_or(0),
                },
            ))
        })
        .collect())
}

/// Sincronizează salvările: `upload = false` descarcă ce e mai nou în cloud, `true` urcă ce e mai nou pe disc
pub async fn sync(client: &reqwest::Client, game: &CloudGame, upload: bool) -> SyncOutcome {
    match sync_inner(client, game, upload).await {
        Ok(o) => o,
        Err(e) => SyncOutcome::Failed(e),
    }
}

async fn sync_inner(client: &reqwest::Client, game: &CloudGame, upload: bool) -> Result<SyncOutcome, String> {
    let session = crate::gog::load_session().ok_or("nu ești conectat la GOG")?;
    // Reîmprospătează sesiunea utilizatorului dacă e nevoie (refresh token-ul rămâne valid)
    crate::gog::access_token(client).await?;
    let session = crate::gog::load_session().unwrap_or(session);

    let (client_id, secret) = game_credentials(client, &game.product_id).await?;
    let Some(locations) = save_locations(client, &client_id).await? else {
        return Ok(SyncOutcome::Skipped);
    };
    let token: serde_json::Value = client
        .get("https://auth.gog.com/token")
        .query(&[
            ("client_id", client_id.as_str()),
            ("client_secret", secret.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", session.refresh_token.as_str()),
            ("without_new_session", "1"),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let token = token["access_token"].as_str().ok_or("GOG nu a dat acces la cloudul jocului")?.to_string();
    let base = format!("{}/{}/{}", STORAGE, session.user_id, client_id);

    let remote = remote_files(client, &base, &token).await?;
    let mut changed = 0usize;
    for (name, location) in &locations {
        let Some(dir) = resolve_location(location, game) else { continue };
        let local = local_files(&dir, name);
        if upload {
            for (key, file) in &local {
                let newer = match remote.get(key) {
                    Some(r) => r.hash != file.hash && file.modified > r.modified,
                    None => true,
                };
                if !newer {
                    continue;
                }
                let data = fs::read(&file.path).map_err(|e| e.to_string())?;
                let resp = client
                    .put(format!("{}/{}", base, encode_path(key)))
                    .bearer_auth(&token)
                    .header("Etag", &file.hash)
                    .header("X-Object-Meta-LocalLastModified", rfc3339(file.modified))
                    .body(data)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                if !resp.status().is_success() {
                    return Err(format!("urcarea {} a eșuat (HTTP {})", key, resp.status()));
                }
                changed += 1;
            }
        } else {
            let prefix = format!("{}/", name);
            for (key, r) in remote.iter().filter(|(k, _)| k.starts_with(&prefix)) {
                // Numele vin de la server: validate la fel pe Linux și Windows (și `\\` e separator
                // acolo), ca o intrare de tipul `..\\..\\x` să nu poată ieși din folderul de salvări
                let Some(rel) = crate::fsutil::safe_relative_path(&key[prefix.len()..]) else {
                    continue;
                };
                let newer = match local.get(key) {
                    Some(l) => l.hash != r.hash && r.modified > l.modified,
                    None => true,
                };
                if !newer {
                    continue;
                }
                let resp = client
                    .get(format!("{}/{}", base, encode_path(key)))
                    .bearer_auth(&token)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                if !resp.status().is_success() {
                    return Err(format!("descărcarea {} a eșuat (HTTP {})", key, resp.status()));
                }
                let data = resp.bytes().await.map_err(|e| e.to_string())?;
                // Folderele intermediare se creează fără să urmeze link-uri deja existente
                fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let parent = crate::fsutil::create_dirs_no_follow(
                    &dir,
                    rel.parent().unwrap_or_else(|| Path::new("")),
                )?;
                let Some(file_name) = rel.file_name() else { continue };
                let dest = parent.join(file_name);
                // Scriere atomică: un fișier temporar mutat peste salvare doar când e complet.
                // Temporarul e creat exclusiv (un link rămas în locul lui e șters, nu urmat).
                let tmp = dest.with_extension("nexusdeck-tmp");
                if fs::symlink_metadata(&tmp).is_ok() {
                    fs::remove_file(&tmp).map_err(|e| e.to_string())?;
                }
                {
                    use std::io::Write;
                    let mut f = fs::File::options()
                        .write(true)
                        .create_new(true)
                        .open(&tmp)
                        .map_err(|e| e.to_string())?;
                    f.write_all(&data).map_err(|e| e.to_string())?;
                }
                fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
                if r.modified > 0 {
                    if let Ok(f) = fs::File::options().write(true).open(&dest) {
                        let _ = f.set_modified(UNIX_EPOCH + Duration::from_secs(r.modified));
                    }
                }
                changed += 1;
            }
        }
    }
    Ok(match (changed, upload) {
        (0, _) => SyncOutcome::UpToDate,
        (_, true) => SyncOutcome::Uploaded,
        (_, false) => SyncOutcome::Downloaded,
    })
}

fn encode_path(key: &str) -> String {
    key.split('/').map(|p| urlencoding::encode(p)).collect::<Vec<_>>().join("/")
}

/// `2024-11-05T10:31:15+00:00`, `...Z` sau cu fracțiuni de secundă -> secunde Unix
fn parse_rfc3339(s: &str) -> Option<u64> {
    let s = s.trim();
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>());
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let (clock, offset_secs) = if let Some(c) = time.strip_suffix('Z') {
        (c, 0i64)
    } else if let Some(i) = time.rfind(['+', '-']) {
        let sign = if &time[i..i + 1] == "-" { -1 } else { 1 };
        let off = time[i + 1..].replace(':', "");
        let hh: i64 = off.get(0..2)?.parse().ok()?;
        let mm: i64 = off.get(2..4).unwrap_or("0").parse().ok()?;
        (&time[..i], sign * (hh * 3600 + mm * 60))
    } else {
        (time, 0)
    };
    let mut c = clock.split(':');
    let hh: i64 = c.next()?.parse().ok()?;
    let mi: i64 = c.next()?.parse().ok()?;
    let ss: i64 = c.next().unwrap_or("0").split('.').next()?.parse().ok()?;
    // Zile de la 1970-01-01 (algoritmul lui Howard Hinnant)
    let yy = if m <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hh * 3600 + mi * 60 + ss - offset_secs;
    u64::try_from(secs).ok()
}

/// Secunde Unix -> `2024-11-05T10:31:15+00:00`
fn rfc3339(secs: u64) -> String {
    crate::launch_log::format_utc(secs).replacen(' ', "T", 1).replace(" UTC", "+00:00")
}

/// MD5 (RFC 1321): cloudul GOG identifică fișierele după hash-ul MD5
fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
        14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15,
        21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32).collect();
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = chunk.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    [a0, b0, c0, d0].iter().flat_map(|v| v.to_le_bytes()).map(|b| format!("{:02x}", b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_known_values() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"The quick brown fox jumps over the lazy dog"), "9e107d9d372bb6826bd81d3542a419d6");
        assert_eq!(md5_hex(&[b'a'; 1000]), "cabe45dcc9ae5b66ba86600cca6b8ba8");
    }

    #[test]
    fn parses_gog_timestamps() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("2024-11-05T10:31:15+0000"), Some(1730802675));
        assert_eq!(parse_rfc3339("2024-11-05T12:31:15.123+02:00"), Some(1730802675));
        assert_eq!(rfc3339(1730802675), "2024-11-05T10:31:15+00:00");
    }

    #[test]
    fn resolves_save_locations_inside_the_prefix() {
        let d = std::env::temp_dir().join(format!("nd_gogcloud_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("pfx/drive_c/users/steamuser")).unwrap();
        let g = CloudGame { product_id: "1".into(), install_path: d.join("game"), wine_prefix: Some(d.join("pfx")) };
        assert_eq!(
            resolve_location("<?DOCUMENTS?>\\The Witcher\\saves", &g),
            Some(d.join("pfx/drive_c/users/steamuser/Documents/The Witcher/saves"))
        );
        assert_eq!(resolve_location("<?INSTALL?>/save", &g), Some(d.join("game/save")));
        assert_eq!(resolve_location("<?INSTALL?>/../../etc", &g), None);
        let _ = fs::remove_dir_all(&d);
    }
}
