//! Runner-ele GE-Proton descărcate de NexusDeck: lista release-urilor, descărcare cu progres,
//! dezarhivare sigură (într-un folder temporar), ștergere.

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use tar::Archive;

use crate::events::Events;
use crate::throttle;

#[derive(Serialize, Deserialize, Clone)]
pub struct GitHubReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct GitHubRelease {
    pub tag_name: String,
    pub published_at: String,
    pub assets: Vec<GitHubReleaseAsset>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct AvailableRunnerRelease {
    pub tag_name: String,
    pub published_at: String,
    pub download_url: String,
    pub asset_name: String,
    pub size_mb: u64,
    pub installed: bool,
}

/// Ultimele release-uri GE-Proton de pe GitHub și dacă sunt deja instalate
pub async fn fetch_available() -> Result<Vec<AvailableRunnerRelease>, String> {
    let client = reqwest::Client::builder()
    .user_agent("NexusDeck-Launcher/1.0")
    .build()
    .map_err(|e| e.to_string())?;

    let resp = client
    .get("https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases?per_page=12")
    .send()
    .await
    .map_err(|e| format!("Eroare rețea GitHub: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API a returnat status: {}", resp.status()));
    }

    let releases: Vec<GitHubRelease> = resp
    .json()
    .await
    .map_err(|e| format!("Eroare parsare JSON: {}", e))?;

    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let custom_dir = PathBuf::from(&home).join(".nexusdeck").join("runners");

    let mut results = Vec::new();
    for rel in releases {
        // Arhiva pentru procesorul acestui sistem (nu build-ul -aarch64 pe x86_64)
        if let Some(asset) = rel.assets.iter().find(|a| a.name.ends_with(".tar.gz") && !crate::runners::foreign_arch(&a.name)) {
            let folder_name = asset.name.trim_end_matches(".tar.gz");
            // Instalat prin NexusDeck sau deja prezent în folderul de tool-uri al Steam
            let installed = custom_dir.join(folder_name).exists()
                || PathBuf::from(&home).join(".steam/root/compatibilitytools.d").join(folder_name).exists();

            results.push(AvailableRunnerRelease {
                tag_name: rel.tag_name,
                published_at: rel.published_at.split('T').next().unwrap_or("").to_string(),
                         download_url: asset.browser_download_url.clone(),
                         asset_name: asset.name.clone(),
                         size_mb: asset.size / (1024 * 1024),
                         installed,
            });
        }
    }

    Ok(results)
}

/// Acceptăm arhive de runner doar de pe pagina de release-uri a proiectului GE-Proton.
/// (GitHub redirecționează apoi spre CDN-ul lui; verificăm doar URL-ul inițial.)
pub fn is_allowed_runner_url(url: &str) -> bool {
    match reqwest::Url::parse(url) {
        Ok(u) => {
            u.scheme() == "https"
                && u.host_str() == Some("github.com")
                && u.path().starts_with("/GloriousEggroll/proton-ge-custom/releases/download/")
        }
        Err(_) => false,
    }
}

/// Descarcă arhiva direct pe disc (nu o ține în memorie) și raportează progresul real.
async fn download_runner_archive(
    events: &Events,
    tag_name: &str,
    asset_name: &str,
    url: &str,
    dest: &Path,
) -> Result<(), String> {
    use std::io::Write;

    let client = reqwest::Client::builder()
        .user_agent("NexusDeck-Launcher/1.0")
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Eroare descărcare: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("Descărcare eșuată (HTTP {})", resp.status()));
    }

    let total = resp.content_length().unwrap_or(0);
    let file = fs::File::create(dest).map_err(|e| format!("Nu s-a putut crea fișierul temporar: {}", e))?;
    // Buffer mare: scrierile pe disc au loc o dată pe ~1 MiB, nu la fiecare pachet de rețea
    let mut writer = std::io::BufWriter::with_capacity(1 << 20, file);

    let mut downloaded: u64 = 0;
    let mut last_percent: i64 = -1;
    let mut throttle = throttle::Throttle::new();

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Eroare citire arhivă: {}", e))?
    {
        writer
            .write_all(&chunk)
            .map_err(|e| format!("Eroare scriere pe disc: {}", e))?;
        downloaded += chunk.len() as u64;
        throttle.after_chunk(chunk.len()).await;

        if total > 0 {
            let percent = (downloaded * 100 / total) as i64;
            if percent != last_percent {
                last_percent = percent;
                let _ = events.emit(
                    "runner-install-progress",
                    serde_json::json!({
                        "tag": tag_name,
                        "stage": "downloading",
                        "percent": percent,
                        "message": format!("Se descarcă {}... {}%", asset_name, percent)
                    }),
                );
            }
        }
    }

    writer
        .flush()
        .map_err(|e| format!("Eroare scriere pe disc: {}", e))?;

    if total > 0 && downloaded != total {
        return Err("Descărcare incompletă. Încearcă din nou.".to_string());
    }
    Ok(())
}

/// Dezarhivează într-un folder temporar și abia apoi mută rezultatul în `runners/`:
/// o eroare la jumătate nu mai lasă un runner pe jumătate instalat, care ar apărea ca „instalat".
fn extract_runner_archive(
    archive_path: &Path,
    extract_dir: &Path,
    runners_dir: &Path,
) -> Result<(), String> {
    let _ = fs::remove_dir_all(extract_dir);
    fs::create_dir_all(extract_dir).map_err(|e| e.to_string())?;

    let file = fs::File::open(archive_path).map_err(|e| format!("Eroare citire arhivă: {}", e))?;
    let tar = GzDecoder::new(std::io::BufReader::new(file));
    let mut archive = Archive::new(tar);
    archive
        .unpack(extract_dir)
        .map_err(|e| format!("Eroare dezarhivare: {}", e))?;

    let mut moved = 0usize;
    for entry in fs::read_dir(extract_dir).map_err(|e| e.to_string())?.flatten() {
        let dest = runners_dir.join(entry.file_name());
        // Reinstalare: o înlocuim pe cea veche abia acum, după ce noua versiune s-a extras cu succes
        if dest.is_dir() {
            fs::remove_dir_all(&dest).map_err(|e| format!("Nu s-a putut înlocui versiunea veche: {}", e))?;
        } else if dest.exists() {
            fs::remove_file(&dest).map_err(|e| e.to_string())?;
        }
        fs::rename(entry.path(), &dest)
            .map_err(|e| format!("Nu s-a putut finaliza instalarea: {}", e))?;
        moved += 1;
    }

    if moved == 0 {
        return Err("Arhiva descărcată este goală.".to_string());
    }
    Ok(())
}

/// Descarcă și instalează un release GE-Proton în `~/.nexusdeck/runners`.
/// Progresul: evenimentul `runner-install-progress` (downloading / extracting).
pub async fn install_release(
    events: &Events,
    tag_name: String,
    download_url: String,
    asset_name: String,
) -> Result<String, String> {
    if !is_allowed_runner_url(&download_url) {
        return Err("URL de descărcare nepermis.".to_string());
    }

    // Tag-ul intră în numele fișierelor temporare: păstrăm doar caractere sigure
    let safe_tag: String = tag_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_')
        .collect();
    if safe_tag.is_empty() {
        return Err("Tag invalid.".to_string());
    }

    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let runners_dir = PathBuf::from(&home).join(".nexusdeck").join("runners");
    fs::create_dir_all(&runners_dir).map_err(|e| e.to_string())?;

    let archive_path = runners_dir.join(format!(".download-{}.tar.gz", safe_tag));
    let extract_dir = runners_dir.join(format!(".extract-{}", safe_tag));

    let _ = events.emit(
        "runner-install-progress",
        serde_json::json!({
            "tag": tag_name,
            "stage": "downloading",
            "percent": 0,
            "message": format!("Se descarcă {}...", asset_name)
        }),
    );

    if let Err(e) =
        download_runner_archive(events, &tag_name, &asset_name, &download_url, &archive_path).await
    {
        let _ = fs::remove_file(&archive_path);
        return Err(e);
    }

    let _ = events.emit(
        "runner-install-progress",
        serde_json::json!({
            "tag": tag_name,
            "stage": "extracting",
            "message": "Se dezarhivează în ~/.nexusdeck/runners..."
        }),
    );

    let (archive_for_task, extract_for_task, runners_for_task) =
        (archive_path.clone(), extract_dir.clone(), runners_dir.clone());
    let result = tokio::task::spawn_blocking(move || {
        extract_runner_archive(&archive_for_task, &extract_for_task, &runners_for_task)
    })
    .await
    .map_err(|e| e.to_string());

    // Curățenie, indiferent de rezultat
    let _ = fs::remove_file(&archive_path);
    let _ = fs::remove_dir_all(&extract_dir);

    result??;

    Ok(format!("{} a fost instalat cu succes!", tag_name))
}

/// Șterge un runner instalat prin NexusDeck (doar din `~/.nexusdeck/runners`)
pub fn delete_custom_blocking(runner_path: String) -> Result<(), String> {
    let not_allowed = || "Poți șterge doar runner-ii instalați în ~/.nexusdeck/runners.".to_string();

    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let allowed_base = PathBuf::from(&home).join(".nexusdeck").join("runners");
    let raw_target = PathBuf::from(&runner_path);

    // `starts_with` compară lexical: `~/.nexusdeck/runners/..` ar trece de verificare de mai jos
    // și ar șterge tot `~/.nexusdeck`. Refuzăm orice cale cu componente `..`.
    if raw_target
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(not_allowed());
    }

    // Dacă primim .../GE-Proton9-20/files/bin/wine, urcăm la folderul GE-Proton9-20
    let target = raw_target
    .ancestors()
    .find(|p| p.parent() == Some(allowed_base.as_path()))
    .map(|p| p.to_path_buf())
    .unwrap_or(raw_target);

    if !target.starts_with(&allowed_base) || target == allowed_base {
        return Err(not_allowed());
    }

    if target.exists() {
        // A doua verificare, pe calea reală: un symlink din runners/ nu trebuie să ne scoată din folder
        if let (Ok(canon_target), Ok(canon_base)) =
            (fs::canonicalize(&target), fs::canonicalize(&allowed_base))
        {
            if !canon_target.starts_with(&canon_base) || canon_target == canon_base {
                return Err(not_allowed());
            }
        }
        fs::remove_dir_all(&target).map_err(|e| format!("Nu s-a putut șterge: {}", e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn foreign_arch_runner_names() {
        use crate::runners::foreign_arch;
        if cfg!(target_arch = "x86_64") {
            assert!(foreign_arch("GE-Proton11-19-aarch64.tar.gz"));
            assert!(foreign_arch("/home/u/.nexusdeck/runners/GE-Proton11-19-aarch64/files/bin/wine"));
            assert!(!foreign_arch("GE-Proton11-19.tar.gz"));
        }
    }

    use super::*;

    #[test]
    fn only_ge_proton_release_urls_are_allowed() {
        assert!(is_allowed_runner_url(
            "https://github.com/GloriousEggroll/proton-ge-custom/releases/download/GE-Proton10-26/GE-Proton10-26.tar.gz"
        ));
        assert!(!is_allowed_runner_url("http://github.com/GloriousEggroll/proton-ge-custom/releases/download/x.tar.gz"));
        assert!(!is_allowed_runner_url("https://example.com/GloriousEggroll/proton-ge-custom/releases/download/x.tar.gz"));
        assert!(!is_allowed_runner_url("https://github.com/someone/else/releases/download/x.tar.gz"));
    }

    #[test]
    fn delete_refuses_paths_outside_runners() {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        let base = PathBuf::from(&home).join(".nexusdeck").join("runners");
        assert!(delete_custom_blocking(base.join("..").to_string_lossy().to_string()).is_err());
        assert!(delete_custom_blocking(base.to_string_lossy().to_string()).is_err());
        assert!(delete_custom_blocking("/usr/bin/wine".into()).is_err());
    }
}
