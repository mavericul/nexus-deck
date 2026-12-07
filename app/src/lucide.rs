// Toate iconițele lucide (ui/lucide.txt, generat din src/lucide.min.js și src/lucideCategories.js
// ale aplicației): pentru pattern-ul cu iconițe custom și browserul de iconițe din Theme Centre.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

static RAW: &str = include_str!("../ui/lucide.txt");

struct Data {
    /// cheia PascalCase din lucide -> conținutul <svg>
    bodies: HashMap<&'static str, &'static str>,
    /// Numele valide (datalist-ul din aplicație)
    names: Vec<&'static str>,
    /// (id, titlu, iconițe)
    cats: Vec<(&'static str, &'static str, Vec<&'static str>)>,
    tags: HashMap<&'static str, &'static str>,
    /// Toate iconițele din categorii, sortate (allLucideNames)
    all: Vec<&'static str>,
}

fn data() -> &'static Data {
    static D: OnceLock<Data> = OnceLock::new();
    D.get_or_init(|| {
        let mut d = Data { bodies: HashMap::new(), names: Vec::new(), cats: Vec::new(), tags: HashMap::new(), all: Vec::new() };
        for line in RAW.lines() {
            let mut p = line.split('\t');
            match p.next() {
                Some("I") => {
                    if let (Some(k), Some(b)) = (p.next(), p.next()) {
                        d.bodies.insert(k, b);
                    }
                }
                Some("N") => d.names = p.next().unwrap_or("").split(',').filter(|s| !s.is_empty()).collect(),
                Some("C") => {
                    if let (Some(id), Some(title), Some(list)) = (p.next(), p.next(), p.next()) {
                        d.cats.push((id, title, list.split(',').filter(|s| !s.is_empty()).collect()));
                    }
                }
                Some("T") => {
                    if let (Some(n), Some(t)) = (p.next(), p.next()) {
                        d.tags.insert(n, t);
                    }
                }
                _ => {}
            }
        }
        let mut all: Vec<&str> = d.cats.iter().flat_map(|c| c.2.iter().copied()).collect();
        all.sort_unstable();
        all.dedup();
        d.all = all;
        d
    })
}

/// lucideIconKey: "gamepad-2" -> "Gamepad2"
fn key(name: &str) -> String {
    name.split(|c| c == '-' || c == '_')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut c = s.chars();
            c.next().map(|f| f.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect::<String>()).unwrap_or_default()
        })
        .collect()
}

/// Conținutul <svg> al unei iconițe (getLucideIconNode)
pub fn body(name: &str) -> Option<&'static str> {
    let clean = name.trim().to_lowercase();
    if clean.is_empty() || !clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    data().bodies.get(key(&clean).as_str()).copied()
}

pub fn exists(name: &str) -> bool {
    body(name).is_some()
}

/// Iconița ca imagine (albă, colorată apoi cu tint), din cache
pub fn image(name: &str) -> slint::Image {
    thread_local! {
        static CACHE: RefCell<HashMap<String, slint::Image>> = RefCell::new(HashMap::new());
    }
    if let Some(img) = CACHE.with(|c| c.borrow().get(name).cloned()) {
        return img;
    }
    let Some(b) = body(name) else { return slint::Image::default() };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{b}</svg>"##
    );
    let img = slint::Image::load_from_svg_data(svg.as_bytes()).unwrap_or_default();
    CACHE.with(|c| c.borrow_mut().insert(name.to_string(), img.clone()));
    img
}

/// Categoriile (id, titlu, câte iconițe), sortate după titlu
pub fn categories() -> Vec<(&'static str, &'static str, usize)> {
    let mut v: Vec<_> = data().cats.iter().filter(|c| !c.2.is_empty()).map(|c| (c.0, c.1, c.2.len())).collect();
    v.sort_by(|a, b| a.1.cmp(b.1));
    v
}

/// iconsForBrowser: categoria ("popular", "all" sau un id) și căutarea (nume sau etichete)
pub fn browse(category: &str, query: &str, popular: &[&'static str]) -> Vec<&'static str> {
    let d = data();
    let q = query.trim().to_lowercase();
    let pool: Vec<&'static str> = match category {
        "popular" if q.is_empty() => popular.to_vec(),
        "popular" | "all" => d.all.clone(),
        id => d.cats.iter().find(|c| c.0 == id).map(|c| c.2.clone()).unwrap_or_default(),
    };
    let pool = pool.into_iter().filter(|n| exists(n));
    if q.is_empty() {
        return pool.collect();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    pool.filter(|n| {
        let hay = format!("{n} {}", d.tags.get(n).copied().unwrap_or("")).to_lowercase();
        terms.iter().all(|t| hay.contains(t))
    })
    .collect()
}

#[allow(dead_code)]
pub fn names() -> &'static [&'static str] {
    &data().names
}
