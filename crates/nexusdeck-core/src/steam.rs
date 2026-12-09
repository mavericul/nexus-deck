//! Clientul Steam (și Lutris): jocurile instalate și deținute, plus istoricul de joc.
use crate::library::Game;
use crate::steam_history;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

struct BinVdfReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BinVdfReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    fn read_u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn read_u32(&mut self) -> Option<u32> {
        let bytes = self.data.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }

    fn read_i64(&mut self) -> Option<i64> {
        let bytes = self.data.get(self.pos..self.pos + 8)?;
        self.pos += 8;
        Some(i64::from_le_bytes(bytes.try_into().ok()?))
    }

    fn skip(&mut self, n: usize) -> bool {
        if self.pos.saturating_add(n) <= self.data.len() {
            self.pos += n;
            true
        } else {
            false
        }
    }

    fn read_cstring(&mut self) -> Option<String> {
        let start = self.pos;
        while self.pos < self.data.len() && self.data[self.pos] != 0 {
            self.pos += 1;
        }
        if self.pos >= self.data.len() {
            return None;
        }
        let s = String::from_utf8_lossy(&self.data[start..self.pos]).to_string();
        self.pos += 1;
        Some(s)
    }

    fn skip_wstring(&mut self) -> bool {
        while self.pos + 1 < self.data.len() {
            if self.data[self.pos] == 0 && self.data[self.pos + 1] == 0 {
                self.pos += 2;
                return true;
            }
            self.pos += 2;
        }
        false
    }

    fn read_key(&mut self, string_table: Option<&[String]>) -> Option<String> {
        if let Some(table) = string_table {
            let idx = self.read_u32()? as usize;
            Some(table.get(idx).cloned().unwrap_or_default())
        } else {
            self.read_cstring()
        }
    }
}

fn parse_steam_shortcuts_vdf(
    path: &Path,
    shortcut_ids: &mut std::collections::HashSet<u64>,
    shortcut_names: &mut std::collections::HashSet<String>,
) {
    let Ok(data) = fs::read(path) else {
        return;
    };
    let mut r = BinVdfReader::new(&data, 0);

    fn walk(
        r: &mut BinVdfReader,
        shortcut_ids: &mut std::collections::HashSet<u64>,
        shortcut_names: &mut std::collections::HashSet<String>,
    ) -> bool {
        while let Some(vtype) = r.read_u8() {
            if vtype == 0x08 {
                return true;
            }
            let Some(key) = r.read_cstring() else {
                return false;
            };
            match vtype {
                0x00 => {
                    if !walk(r, shortcut_ids, shortcut_names) {
                        return false;
                    }
                }
                0x01 => {
                    let Some(val) = r.read_cstring() else {
                        return false;
                    };
                    if key.eq_ignore_ascii_case("appname") && !val.trim().is_empty() {
                        shortcut_names.insert(val.trim().to_lowercase());
                    }
                }
                0x02 => {
                    let Some(val) = r.read_u32() else {
                        return false;
                    };
                    if key.eq_ignore_ascii_case("appid") && val != 0 {
                        let id64 = val as u64;
                        shortcut_ids.insert(id64);
                        shortcut_ids.insert(id64 & 0x7FFF_FFFF);
                        shortcut_ids.insert((id64 << 32) | 0x0200_0000);
                    }
                }
                0x03 | 0x04 | 0x06 => {
                    if !r.skip(4) {
                        return false;
                    }
                }
                0x05 => {
                    if !r.skip_wstring() {
                        return false;
                    }
                }
                0x07 | 0x0A => {
                    if !r.skip(8) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    walk(&mut r, shortcut_ids, shortcut_names);
}

fn parse_steam_appinfo_vdf(path: &Path) -> HashMap<u32, (String, String)> {
    let mut result = HashMap::new();
    let Ok(data) = fs::read(path) else {
        return result;
    };
    let mut r = BinVdfReader::new(&data, 0);
    let Some(magic) = r.read_u32() else {
        return result;
    };
    let Some(_universe) = r.read_u32() else {
        return result;
    };

    let string_table: Option<Vec<String>> = if magic == 0x0756_4429 {
        let Some(offset) = r.read_i64() else {
            return result;
        };
        if offset <= 0 || (offset as usize) >= data.len() {
            return result;
        }
        let mut st_reader = BinVdfReader::new(&data, offset as usize);
        let Some(count) = st_reader.read_u32() else {
            return result;
        };
        let mut strings = Vec::with_capacity(count.min(200_000) as usize);
        for _ in 0..count {
            let Some(s) = st_reader.read_cstring() else {
                break;
            };
            strings.push(s);
        }
        Some(strings)
    } else if magic == 0x0756_4427 || magic == 0x0756_4428 {
        None
    } else {
        return result;
    };

    fn walk_app_vdf(
        r: &mut BinVdfReader,
        end_pos: usize,
        string_table: Option<&[String]>,
        in_common: bool,
        name_out: &mut String,
        type_out: &mut String,
    ) -> bool {
        while r.pos < end_pos {
            let Some(vtype) = r.read_u8() else {
                return false;
            };
            if vtype == 0x08 {
                return true;
            }
            let Some(key) = r.read_key(string_table) else {
                return false;
            };
            match vtype {
                0x00 => {
                    let is_common = in_common || key.eq_ignore_ascii_case("common");
                    if !walk_app_vdf(r, end_pos, string_table, is_common, name_out, type_out) {
                        return false;
                    }
                }
                0x01 => {
                    let Some(val) = r.read_cstring() else {
                        return false;
                    };
                    if in_common {
                        if key.eq_ignore_ascii_case("name") && name_out.is_empty() {
                            *name_out = val;
                        } else if key.eq_ignore_ascii_case("type") && type_out.is_empty() {
                            *type_out = val.to_lowercase();
                        }
                    }
                }
                0x02 | 0x03 | 0x04 | 0x06 => {
                    if !r.skip(4) {
                        return false;
                    }
                }
                0x05 => {
                    if !r.skip_wstring() {
                        return false;
                    }
                }
                0x07 | 0x0A => {
                    if !r.skip(8) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    loop {
        let Some(app_id) = r.read_u32() else {
            break;
        };
        if app_id == 0 {
            break;
        }
        let Some(size) = r.read_u32() else {
            break;
        };
        let next_entry = r.pos.saturating_add(size as usize);
        if next_entry > data.len() || size < 60 {
            break;
        }
        r.pos += 60;

        let mut app_name = String::new();
        let mut app_type = String::new();
        walk_app_vdf(
            &mut r,
            next_entry,
            string_table.as_deref(),
                     false,
                     &mut app_name,
                     &mut app_type,
        );

        if !app_name.is_empty() {
            result.insert(app_id, (app_name, app_type));
        }
        r.pos = next_entry;
    }

    result
}

fn parse_steam_packageinfo_vdf(path: &Path) -> std::collections::HashSet<u32> {
    let mut app_ids = std::collections::HashSet::new();
    let Ok(data) = fs::read(path) else {
        return app_ids;
    };
    let mut r = BinVdfReader::new(&data, 0);
    let Some(magic) = r.read_u32() else {
        return app_ids;
    };
    let Some(_universe) = r.read_u32() else {
        return app_ids;
    };

    let has_pics_token = magic >= 0x0656_5528;

    fn walk_pkg_vdf(
        r: &mut BinVdfReader,
        in_appids: bool,
        app_ids: &mut std::collections::HashSet<u32>,
    ) -> bool {
        while let Some(vtype) = r.read_u8() {
            if vtype == 0x08 {
                return true;
            }
            let Some(key) = r.read_cstring() else {
                return false;
            };
            match vtype {
                0x00 => {
                    let is_appids = in_appids || key.eq_ignore_ascii_case("appids");
                    if !walk_pkg_vdf(r, is_appids, app_ids) {
                        return false;
                    }
                }
                0x01 => {
                    if r.read_cstring().is_none() {
                        return false;
                    }
                }
                0x02 => {
                    let Some(val) = r.read_u32() else {
                        return false;
                    };
                    if in_appids && val != 0 {
                        app_ids.insert(val);
                    }
                }
                0x03 | 0x04 | 0x06 => {
                    if !r.skip(4) {
                        return false;
                    }
                }
                0x05 => {
                    if !r.skip_wstring() {
                        return false;
                    }
                }
                0x07 | 0x0A => {
                    if !r.skip(8) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    loop {
        let Some(pkg_id) = r.read_u32() else {
            break;
        };
        if pkg_id == 0xFFFF_FFFF {
            break;
        }
        let header_skip = if has_pics_token { 32 } else { 24 };
        if !r.skip(header_skip) {
            break;
        }
        if !walk_pkg_vdf(&mut r, false, &mut app_ids) {
            break;
        }
    }

    app_ids
}

fn is_valid_steam_game_id(id_str: &str, shortcut_ids: &std::collections::HashSet<u64>) -> bool {
    let Ok(id) = id_str.parse::<u64>() else {
        return false;
    };

    if id == 0 || id >= 2_147_483_648 || shortcut_ids.contains(&id) {
        return false;
    }

    !matches!(
        id,
        7 | 218 | 480 | 228980 | 1070560 | 1391110 | 1493710 | 1628350 | 1826330 | 2348590 | 2805730
    )
}

fn parse_vdf_apps_section(
    content: &str,
    shortcut_ids: &std::collections::HashSet<u64>,
) -> Vec<String> {
    let mut ids = Vec::new();
    let mut brace_depth: usize = 0;
    let mut pending_apps_block = false;
    let mut apps_block_depth: Option<usize> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if line.eq_ignore_ascii_case("\"apps\"") {
            pending_apps_block = true;
            continue;
        }

        if line == "{" {
            brace_depth += 1;
            if pending_apps_block {
                apps_block_depth = Some(brace_depth);
                pending_apps_block = false;
            }
            continue;
        }

        if line == "}" {
            if apps_block_depth == Some(brace_depth) {
                apps_block_depth = None;
            }
            brace_depth = brace_depth.saturating_sub(1);
            continue;
        }

        pending_apps_block = false;

        if apps_block_depth == Some(brace_depth)
            && line.starts_with('"')
            && line.ends_with('"')
            && line.len() > 2
            {
                let inner = &line[1..line.len() - 1];
                if !inner.contains('"') && is_valid_steam_game_id(inner, shortcut_ids) {
                    ids.push(inner.to_string());
                }
            }
    }

    ids
}

/// Locurile în care poate sta clientul Steam (nativ, link-urile ~/.steam, Flatpak).
pub fn steam_roots(home: &str) -> Vec<PathBuf> {
    vec![
        PathBuf::from(format!("{}/.local/share/Steam", home)),
        PathBuf::from(format!("{}/.steam/root", home)),
        PathBuf::from(format!("{}/.steam/steam", home)),
        PathBuf::from(format!("{}/.var/app/com.valvesoftware.Steam/.local/share/Steam", home)),
    ]
}


/// Istoricul din Steam pe ID-ul aplicației: (ultima rulare în ms, minute jucate).
pub fn play_history() -> HashMap<String, (u64, u64)> {
    let home = std::env::var("HOME").unwrap_or_default();
    steam_history::collect(&steam_roots(&home))
        .into_iter()
        .map(|(id, h)| (id.to_string(), (h.last_played * 1000, h.playtime_minutes)))
        .collect()
}

/// Jocurile Steam (instalate și deținute) și cele din Lutris, ca intrări de bibliotecă.
pub fn scan_launchers() -> Vec<Game> {
    let mut games = Vec::new();
    let home = std::env::var("HOME").unwrap_or_default();

    let base_steam_roots = steam_roots(&home);

    let mut shortcut_ids: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let mut shortcut_names: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut app_metadata: HashMap<u32, (String, String)> = HashMap::new();
    let mut package_app_ids: std::collections::HashSet<u32> = std::collections::HashSet::new();

    let mut seen_roots = std::collections::HashSet::new();
    for root in &base_steam_roots {
        if !root.exists() {
            continue;
        }
        let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        if !seen_roots.insert(canon_root) {
            continue;
        }

        let appinfo_path = root.join("appcache/appinfo.vdf");
        if appinfo_path.exists() && app_metadata.is_empty() {
            app_metadata = parse_steam_appinfo_vdf(&appinfo_path);
        }

        let pkginfo_path = root.join("appcache/packageinfo.vdf");
        if pkginfo_path.exists() && package_app_ids.is_empty() {
            package_app_ids = parse_steam_packageinfo_vdf(&pkginfo_path);
        }

        let userdata = root.join("userdata");
        if let Ok(users) = fs::read_dir(&userdata) {
            for user in users.flatten() {
                let shortcuts_path = user.path().join("config/shortcuts.vdf");
                if shortcuts_path.exists() {
                    parse_steam_shortcuts_vdf(
                        &shortcuts_path,
                        &mut shortcut_ids,
                        &mut shortcut_names,
                    );
                }
            }
        }
    }

    let mut steamapps_dirs: Vec<PathBuf> = Vec::new();
    let mut seen_canonical_dirs = std::collections::HashSet::new();

    let mut add_steamapps_dir = |dir: PathBuf| {
        if dir.exists() {
            let canon = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
            if seen_canonical_dirs.insert(canon) {
                steamapps_dirs.push(dir);
            }
        }
    };

    for root in &base_steam_roots {
        let main_steamapps = root.join("steamapps");
        add_steamapps_dir(main_steamapps.clone());

        let lib_folders_vdf = main_steamapps.join("libraryfolders.vdf");
        if let Ok(content) = fs::read_to_string(&lib_folders_vdf) {
            for line in content.lines() {
                if line.contains("\"path\"") {
                    let parts: Vec<&str> = line.split('"').collect();
                    if parts.len() >= 4 {
                        add_steamapps_dir(PathBuf::from(parts[3]).join("steamapps"));
                    }
                }
            }
        }
    }

    let mut found_app_ids = std::collections::HashSet::new();

    for steam_apps in &steamapps_dirs {
        if let Ok(entries) = fs::read_dir(steam_apps) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("appmanifest_") && name.ends_with(".acf") {
                    if let Ok(content) = fs::read_to_string(entry.path()) {
                        let mut title = String::new();
                        let mut app_id = String::new();
                        let mut install_dir = String::new();

                        for line in content.lines() {
                            if line.contains("\"name\"") {
                                let parts: Vec<&str> = line.split('"').collect();
                                if parts.len() >= 4 {
                                    title = parts[3].to_string();
                                }
                            }
                            if line.contains("\"appid\"") {
                                let parts: Vec<&str> = line.split('"').collect();
                                if parts.len() >= 4 {
                                    app_id = parts[3].to_string();
                                }
                            }
                            if line.contains("\"installdir\"") {
                                let parts: Vec<&str> = line.split('"').collect();
                                if parts.len() >= 4 {
                                    install_dir = parts[3].to_string();
                                }
                            }
                        }

                        if !title.is_empty()
                            && is_valid_steam_game_id(&app_id, &shortcut_ids)
                            && !shortcut_names.contains(&title.trim().to_lowercase())
                            && found_app_ids.insert(app_id.clone())
                            {
                                let steam_folder = if !install_dir.is_empty() {
                                    Some(format!("{}/common/{}", steam_apps.to_string_lossy(), install_dir))
                                } else {
                                    Some(format!("{}/common/{}", steam_apps.to_string_lossy(), title))
                                };

                                games.push(Game {
                                    id: format!("steam_{}", app_id),
                                           title,
                                           exe_path: format!("steam://rungameid/{}", app_id),
                                           runner_path: "steam".to_string(),
                                           wine_prefix: steam_folder,
                                           launch_args: None,
                                           save_path: None,
                                           env_vars: None,
                                           use_gamemode: true,
                                           use_mangohud: false,
                                           cover_url: Some(format!(
                                               "https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg",
                                               app_id
                                           )),
                                           banner_url: None,
                                           genre: Some("Action".to_string()),
                                           source: Some("steam".to_string()),
                                           favorite: Some(false),
                                           hidden: Some(false),
                                           tags: Some(vec![]),
                                           playtime_minutes: Some(0),
                                           steam_app_id: Some(app_id.clone()),
                                           protondb_tier: None,
                                           protondb_updated_at: None,
 extra: Default::default(),
                                });
                            }
                    }
                }
            }
        }
    }

    let mut candidate_uninstalled_ids: Vec<String> = Vec::new();
    let mut seen_candidates = found_app_ids.clone();

    for &pkg_app_id in &package_app_ids {
        let id_str = pkg_app_id.to_string();
        if is_valid_steam_game_id(&id_str, &shortcut_ids) && seen_candidates.insert(id_str.clone()) {
            candidate_uninstalled_ids.push(id_str);
        }
    }

    let mut seen_userdata = std::collections::HashSet::new();
    for root in &base_steam_roots {
        let userdata = root.join("userdata");
        if !userdata.exists() {
            continue;
        }
        let canon = fs::canonicalize(&userdata).unwrap_or_else(|_| userdata.clone());
        if !seen_userdata.insert(canon) {
            continue;
        }

        if let Ok(users) = fs::read_dir(&userdata) {
            for user in users.flatten() {
                let user_dir = user.path();

                let vdf_files = [
                    user_dir.join("config/localconfig.vdf"),
                                     user_dir.join("7/remote/sharedconfig.vdf"),
                ];
                for vdf in &vdf_files {
                    if let Ok(content) = fs::read_to_string(vdf) {
                        for app_id in parse_vdf_apps_section(&content, &shortcut_ids) {
                            if seen_candidates.insert(app_id.clone()) {
                                candidate_uninstalled_ids.push(app_id);
                            }
                        }
                    }
                }

                let lib_cache = user_dir.join("config/librarycache");
                if let Ok(entries) = fs::read_dir(lib_cache) {
                    for entry in entries.flatten() {
                        let fname = entry.file_name().to_string_lossy().to_string();
                        if let Some(stem) = fname.strip_suffix(".json") {
                            if is_valid_steam_game_id(stem, &shortcut_ids)
                                && seen_candidates.insert(stem.to_string())
                                {
                                    candidate_uninstalled_ids.push(stem.to_string());
                                }
                        }
                    }
                }
            }
        }
    }

    for app_id in candidate_uninstalled_ids {
        let Ok(num_id) = app_id.parse::<u32>() else {
            continue;
        };

        let resolved_title = if !app_metadata.is_empty() {
            match app_metadata.get(&num_id) {
                Some((name, app_type)) if app_type == "game" => {
                    if shortcut_names.contains(&name.trim().to_lowercase()) {
                        continue;
                    }
                    name.clone()
                }
                _ => continue,
            }
        } else {
            format!("Steam Game {}", app_id)
        };

        games.push(Game {
            id: format!("steam_{}", app_id),
                   title: resolved_title,
                   exe_path: String::new(),
                   runner_path: "steam".to_string(),
                   wine_prefix: None,
                   save_path: None,
                   launch_args: None,
                   env_vars: None,
                   use_gamemode: true,
                   use_mangohud: false,
                   cover_url: Some(format!(
                       "https://cdn.cloudflare.steamstatic.com/steam/apps/{}/library_600x900.jpg",
                       app_id
                   )),
                   banner_url: None,
                   genre: Some("Action".to_string()),
                   source: Some("steam".to_string()),
                   favorite: Some(false),
                   hidden: Some(false),
                   tags: Some(vec![]),
                   playtime_minutes: Some(0),
                   steam_app_id: Some(app_id),
                   protondb_tier: None,
                   protondb_updated_at: None,
 extra: Default::default(),
        });
    }

    // Istoricul din clientul Steam (ultima rulare, timpul total). Interfața îl îmbină cu ce a
    // înregistrat NexusDeck, păstrând valorile mai mari.
    let history = steam_history::collect(&base_steam_roots);
    if !history.is_empty() {
        for g in games.iter_mut() {
            let Some(h) = g
                .steam_app_id
                .as_deref()
                .and_then(|id| id.parse::<u32>().ok())
                .and_then(|id| history.get(&id))
            else {
                continue;
            };
            g.playtime_minutes = Some(h.playtime_minutes);
            if h.last_played > 0 {
                g.extra.insert("last_played".into(), serde_json::json!(h.last_played * 1000));
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let lutris_db = PathBuf::from(format!("{}/.local/share/lutris/pga.db", home));
        if lutris_db.exists() {
            if let Ok(conn) = rusqlite::Connection::open_with_flags(
                lutris_db,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            ) {
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT id, name, slug, runner, directory FROM games WHERE installed = 1",
                ) {
                    let game_iter = stmt.query_map([], |row| {
                        let id: i32 = row.get(0)?;
                        let name: String = row.get(1)?;
                        let slug: String = row.get(2)?;
                        let runner: String = row.get(3)?;
                        let directory: Option<String> = row.get(4).ok().flatten();
                        Ok((id, name, slug, runner, directory))
                    });

                    if let Ok(iter) = game_iter {
                        for g in iter.flatten() {
                            let (id, name, slug, runner, directory) = g;
                            // coperta descărcată deja de Lutris (bannerele lui sunt prea mici)
                            let cover = crate::covers::lutris_local_art(&slug).0;
                            games.push(Game {
                                id: format!("lutris_{}", id),
                                       title: name,
                                       exe_path: format!("lutris:rungame/{}", slug),
                                       runner_path: format!("lutris_{}", runner),
                                       wine_prefix: directory,
                                       launch_args: None,
                                       save_path: None,
                                       env_vars: None,
                                       use_gamemode: true,
                                       use_mangohud: false,
                                       cover_url: cover,
                                       banner_url: None,
                                       genre: Some("Action".to_string()),
                                       source: Some("lutris".to_string()),
                                       favorite: Some(false),
                                       hidden: Some(false),
                                       tags: Some(vec![]),
                                       playtime_minutes: Some(0),
                                       steam_app_id: None,
                                       protondb_tier: None,
                                       protondb_updated_at: None,
 extra: Default::default(),
                            });
                        }
                    }
                }
            }
        }
    }

    games
}

#[derive(serde::Serialize)]
pub struct SteamInstallStatus {
    pub state: String, // "installed" | "downloading" | "not_found"
    pub percent: f32,
}

/// Starea unei instalări pornite în Steam (appmanifest_<id>.acf): instalat / în descărcare / negăsit
pub fn install_status(app_id: String) -> SteamInstallStatus {
    let home = std::env::var("HOME").unwrap_or_default();
    let base_roots = [
        PathBuf::from(format!("{}/.local/share/Steam", home)),
        PathBuf::from(format!("{}/.steam/root", home)),
        PathBuf::from(format!("{}/.steam/steam", home)),
        PathBuf::from(format!(
            "{}/.var/app/com.valvesoftware.Steam/.local/share/Steam",
            home
        )),
    ];

    let mut steamapps_dirs: Vec<PathBuf> = Vec::new();
    for root in &base_roots {
        let main_sa = root.join("steamapps");
        if main_sa.exists() {
            steamapps_dirs.push(main_sa.clone());
            if let Ok(content) = fs::read_to_string(main_sa.join("libraryfolders.vdf")) {
                for line in content.lines() {
                    if line.contains("\"path\"") {
                        let parts: Vec<&str> = line.split('"').collect();
                        if parts.len() >= 4 {
                            let lib_sa = PathBuf::from(parts[3]).join("steamapps");
                            if lib_sa.exists() {
                                steamapps_dirs.push(lib_sa);
                            }
                        }
                    }
                }
            }
        }
    }

    let manifest_name = format!("appmanifest_{}.acf", app_id);
    for sa_dir in steamapps_dirs {
        let acf_path = sa_dir.join(&manifest_name);
        if let Ok(content) = fs::read_to_string(&acf_path) {
            let mut state_flags = String::new();
            let mut bytes_downloaded: u64 = 0;
            let mut bytes_to_download: u64 = 0;

            for line in content.lines() {
                let parts: Vec<&str> = line.split('"').collect();
                if parts.len() >= 4 {
                    match parts[1] {
                        "StateFlags" => state_flags = parts[3].to_string(),
                        "BytesDownloaded" => bytes_downloaded = parts[3].parse().unwrap_or(0),
                        "BytesToDownload" => bytes_to_download = parts[3].parse().unwrap_or(0),
                        _ => {}
                    }
                }
            }

            // StateFlags e un câmp de biți: 4 = complet instalat; 2/256/512/1024 = update necesar
            // / în curs / pe pauză / pornit. Un joc instalat și pornit imediat are 4|64 = "68",
            // iar comparația exactă cu "4" îl raporta „în descărcare” la nesfârșit.
            let flags: u32 = state_flags.trim().parse().unwrap_or(0);
            let fully_installed = flags & 4 != 0 && flags & (2 | 256 | 512 | 1024) == 0;
            if fully_installed {
                return SteamInstallStatus {
                    state: "installed".into(),
                    percent: 100.0,
                };
            }

            let percent = if bytes_to_download > 0 {
                (bytes_downloaded as f32 / bytes_to_download as f32) * 100.0
            } else {
                0.0
            };

            return SteamInstallStatus {
                state: "downloading".into(),
                percent,
            };
        }
    }

    SteamInstallStatus {
        state: "not_found".into(),
        percent: 0.0,
    }
}
