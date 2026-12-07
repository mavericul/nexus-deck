//! backdrop-filter: blur(16px) pentru ferestre și meniuri.
//!
//! Slint nu are blur de fundal, așa că la deschiderea unei ferestre facem o captură
//! a ferestrei fără stratul care se deschide, o micșorăm și aplicăm trei treceri de box
//! blur (aproape de un gaussian cu sigma 16px, cât înseamnă blur(16px) în CSS).

use crate::{AppWindow, Desk};
use slint::{ComponentHandle, Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};

/// kind = "modal" (fereastra obișnuită) sau "top" (confirmarea și meniul contextual).
pub fn capture(ui: &AppWindow, kind: &str) {
    let d = ui.global::<Desk>();
    let modal = kind == "modal";
    if modal {
        d.set_snap_modal(true);
    }
    d.set_snap_top(true);
    let shot = ui.window().take_snapshot();
    d.set_snap_modal(false);
    d.set_snap_top(false);
    let Ok(buf) = shot else { return };
    let sf = ui.window().scale_factor();
    let img = blur(&buf, sf);
    d.set_bd_w(buf.width() as f32 / sf);
    d.set_bd_h(buf.height() as f32 / sf);
    if modal {
        d.set_bd_modal(img);
    } else {
        d.set_bd_top(img);
    }
}

fn blur(src: &SharedPixelBuffer<Rgba8Pixel>, sf: f32) -> Image {
    let (w, h) = (src.width() as usize, src.height() as usize);
    if w == 0 || h == 0 {
        return Image::default();
    }
    // micșorare cu media pe zone de 8 px logici: sigma 16 devine 2 px
    let step = ((8.0 * sf).round() as usize).max(1);
    let (sw, sh) = (w.div_ceil(step), h.div_ceil(step));
    let mut acc = vec![[0f32; 3]; sw * sh];
    let mut cnt = vec![0f32; sw * sh];
    let px = src.as_slice();
    for y in 0..h {
        let row = (y / step) * sw;
        for x in 0..w {
            let p = px[y * w + x];
            let i = row + x / step;
            acc[i][0] += p.r as f32;
            acc[i][1] += p.g as f32;
            acc[i][2] += p.b as f32;
            cnt[i] += 1.0;
        }
    }
    for (a, c) in acc.iter_mut().zip(&cnt) {
        for v in a.iter_mut() {
            *v /= c.max(1.0);
        }
    }
    // trei treceri de box blur cu raza 2 pe fiecare axă (sigma ≈ 2.4 px la scara redusă)
    let mut tmp = vec![[0f32; 3]; sw * sh];
    for _ in 0..3 {
        box_pass(&acc, &mut tmp, sw, sh, 2, true);
        box_pass(&tmp, &mut acc, sw, sh, 2, false);
    }
    let mut out = SharedPixelBuffer::<Rgb8Pixel>::new(sw as u32, sh as u32);
    for (o, a) in out.make_mut_slice().iter_mut().zip(&acc) {
        *o = Rgb8Pixel { r: a[0].round().clamp(0.0, 255.0) as u8, g: a[1].round().clamp(0.0, 255.0) as u8, b: a[2].round().clamp(0.0, 255.0) as u8 };
    }
    Image::from_rgb8(out)
}

fn box_pass(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize, r: usize, horizontal: bool) {
    let n = (2 * r + 1) as f32;
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let idx = |line: usize, k: usize| if horizontal { line * w + k } else { k * w + line };
    for line in 0..lines {
        for k in 0..len {
            let mut s = [0f32; 3];
            for o in 0..=2 * r {
                let kk = (k + o).saturating_sub(r).min(len - 1);
                let p = src[idx(line, kk)];
                s[0] += p[0];
                s[1] += p[1];
                s[2] += p[2];
            }
            dst[idx(line, k)] = [s[0] / n, s[1] / n, s[2] / n];
        }
    }
}
