// Pattern-ul de fundal al temei (BACKGROUND_PATTERNS / buildIconPatternUrl / buildLucideIconGridPattern
// din src/themeEngine.js), desenat ca o dală SVG pe care Slint o repetă pe orizontală și verticală.

/// Dala SVG pentru pattern-ul `key`; `None` pentru „none” sau un pattern necunoscut.
/// `c2` = accentSecondary, `glow` = glowColor, `icons` = iconițele lucide pentru „lucide-icons”.
pub fn tile_svg(key: &str, c2: &str, glow: &str, icons: &[String]) -> Option<String> {
    let svg = |w: f32, h: f32, body: String| {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#)
    };
    // linii de 1px la stânga și sus (linear-gradient ... 1px, transparent 1px)
    let grid = |step: f32, op: f32| {
        format!(r#"<rect x="0" y="0" width="1" height="{step}" fill="{c2}" fill-opacity="{op}"/><rect x="0" y="0" width="{step}" height="1" fill="{c2}" fill-opacity="{op}"/>"#)
    };
    // benzi la 45° (repeating-linear-gradient): perioada `p` pe direcția gradientului, lățime `w`
    let stripes = |p: f32, w: f32, op: f32, flip: bool| {
        let t = p * std::f32::consts::SQRT_2;
        let mut s = String::new();
        for k in -1..=2 {
            let o = k as f32 * t;
            // bandă paralelă cu diagonala, lată `w` (măsurat perpendicular)
            let d = w * std::f32::consts::SQRT_2;
            let pts = if flip {
                format!("{},0 {},0 {},{t} {},{t}", o, o + d, o + d - t, o - t)
            } else {
                format!("{},0 {},0 {},{t} {},{t}", o, o + d, o + d + t, o + t)
            };
            s += &format!(r#"<polygon points="{pts}" fill="{c2}" fill-opacity="{op}"/>"#);
        }
        (t, s)
    };
    Some(match key {
        "dots" => svg(22.0, 22.0, format!(r#"<circle cx="11" cy="11" r="1.3" fill="{c2}" fill-opacity="0.18"/>"#)),
        "dots-dense" => svg(12.0, 12.0, format!(r#"<circle cx="6" cy="6" r="1" fill="{c2}" fill-opacity="0.15"/>"#)),
        "grid" => svg(28.0, 28.0, grid(28.0, 0.09)),
        "blueprint-grid" => {
            let mut b = String::new();
            for i in 0..4 {
                let o = i as f32 * 16.0;
                b += &format!(r#"<rect x="{o}" y="0" width="1" height="64" fill="{c2}" fill-opacity="0.05"/><rect x="0" y="{o}" width="64" height="1" fill="{c2}" fill-opacity="0.05"/>"#);
            }
            b += &grid(64.0, 0.14);
            svg(64.0, 64.0, b)
        }
        "diagonal" => {
            let (t, b) = stripes(12.0, 2.0, 0.07, false);
            svg(t, t, b)
        }
        "crosshatch" => {
            let (t, a) = stripes(14.0, 1.0, 0.06, false);
            let (_, b) = stripes(14.0, 1.0, 0.06, true);
            svg(t, t, a + &b)
        }
        "scanlines" => svg(4.0, 4.0, format!(r#"<rect x="0" y="0" width="4" height="1" fill="{c2}" fill-opacity="0.08"/>"#)),
        "carbon" => svg(
            16.0,
            16.0,
            format!(r#"<circle cx="8" cy="8" r="1.7" fill="{c2}" fill-opacity="0.14"/><circle cx="8" cy="8" r="1.7" fill="{glow}" fill-opacity="0.14"/>"#),
        ),
        "plus" => svg(26.0, 26.0, format!(r#"{}<circle cx="13" cy="13" r="1.5" fill="{c2}" fill-opacity="0.2"/>"#, grid(26.0, 0.06))),
        "icon-gamepad" => format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><g fill="none" stroke="{c2}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" opacity="0.16"><path d="M12 24h20a8 8 0 0 1 8 8v2a8 8 0 0 1-8 8l-5-4H19l-5 4a8 8 0 0 1-8-8v-2a8 8 0 0 1 6-7.8z"/><path d="M15 29v6M12 32h6"/><circle cx="29" cy="30" r="1.4" fill="{c2}"/><circle cx="33" cy="34" r="1.4" fill="{c2}"/></g></svg>"#
        ),
        "icon-star" => format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="56" height="56" viewBox="0 0 56 56"><path d="M28 11l3.6 7.4 8.2 1.2-5.9 5.8 1.4 8.2L28 29.7l-7.3 3.9 1.4-8.2-5.9-5.8 8.2-1.2L28 11z" fill="none" stroke="{c2}" stroke-width="1.6" stroke-linejoin="round" opacity="0.16"/></svg>"#
        ),
        "icon-diamond" => format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="52" height="52" viewBox="0 0 52 52"><polygon points="26,11 40,26 26,41 12,26" fill="none" stroke="{c2}" stroke-width="1.6" stroke-linejoin="round" opacity="0.16"/><polygon points="26,19 32,26 26,33 20,26" fill="none" stroke="{c2}" stroke-width="1.1" opacity="0.120"/></svg>"#
        ),
        "icon-hexagon" => format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="60" viewBox="0 0 60 60"><polygon points="30,11 45,19.7 45,37.3 30,46 15,37.3 15,19.7" fill="none" stroke="{c2}" stroke-width="1.6" stroke-linejoin="round" opacity="0.16"/></svg>"#
        ),
        "lucide-icons" => lucide_grid(icons, c2)?,
        _ => return None,
    })
}

/// 1–3 iconițe lucide în grid (pătrat latin), ca buildLucideIconGridPattern
fn lucide_grid(icons: &[String], c2: &str) -> Option<String> {
    let mut glyphs: Vec<String> = icons.iter().take(3).filter_map(|n| icon_body(n)).collect();
    if glyphs.is_empty() {
        glyphs.push(icon_body("gamepad-2")?);
    }
    let n = glyphs.len();
    let (cell, icon_px) = (56.0f32, 20.0f32);
    let scale = icon_px / 24.0;
    let tile = cell * n as f32;
    let mut body = String::new();
    for row in 0..n {
        for col in 0..n {
            let x = col as f32 * cell + (cell - icon_px) / 2.0;
            let y = row as f32 * cell + (cell - icon_px) / 2.0;
            body += &format!(r#"<g transform="translate({x} {y}) scale({scale:.4})">{}</g>"#, glyphs[(row + col) % n]);
        }
    }
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{tile}" height="{tile}" viewBox="0 0 {tile} {tile}"><g fill="none" stroke="{c2}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" opacity="0.16">{body}</g></svg>"#
    ))
}

/// Conținutul (fără eticheta <svg>) unei iconițe din ui/icons, dacă există
fn icon_body(name: &str) -> Option<String> {
    if let Some(b) = crate::lucide::body(name) {
        return Some(b.to_string());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/icons").join(format!("{name}.svg"));
    let src = std::fs::read_to_string(path).ok()?;
    let start = src.find('>')? + 1;
    let end = src.rfind("</svg>")?;
    Some(src[start..end].to_string())
}

pub fn image(key: &str, c2: &str, glow: &str, icons: &[String]) -> Option<slint::Image> {
    let svg = tile_svg(key, c2, glow, icons)?;
    slint::Image::load_from_svg_data(svg.as_bytes()).ok()
}
