// Easter egg-ul Tux Runner (initTuxRunnerEasterEgg din main.js): 5 clicuri rapide pe logo.
// Aceeași fizică și aceleași obstacole, la pas fix de 60 pe secundă; recordul rămâne în
// nexus_tux_highscore, ca în aplicație.

use super::*;
use std::time::{Duration, Instant};

const W: f32 = 640.0;
const GROUND: f32 = 185.0;
const TUX_X: f32 = 55.0;
const TUX_W: f32 = 30.0;
const TUX_H: f32 = 36.0;
const GRAVITY: f32 = 0.65;
const JUMP: f32 = -11.5;
const STEP: f32 = 1000.0 / 60.0;
const HIGH_KEY: &str = "nexus_tux_highscore";

#[derive(Clone, Copy)]
struct Obs {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    bsod: bool,
}

pub struct TuxUi {
    playing: bool,
    over: bool,
    score: f32,
    high: u32,
    speed: f32,
    frame: u32,
    y: f32,
    vy: f32,
    grounded: bool,
    obstacles: Vec<Obs>,
    clouds: [(f32, f32, f32); 3],
    timer: slint::Timer,
    last: Option<Instant>,
    acc: f32,
    clicks: u32,
    last_click: Option<Instant>,
    seed: u64,
}

impl Default for TuxUi {
    fn default() -> Self {
        TuxUi {
            playing: false,
            over: false,
            score: 0.0,
            high: 0,
            speed: 5.2,
            frame: 0,
            y: GROUND - TUX_H,
            vy: 0.0,
            grounded: true,
            obstacles: Vec::new(),
            clouds: [(120.0, 35.0, 46.0), (380.0, 55.0, 60.0), (560.0, 28.0, 40.0)],
            timer: slint::Timer::default(),
            last: None,
            acc: 0.0,
            clicks: 0,
            last_click: None,
            seed: 0,
        }
    }
}

impl TuxUi {
    /// Math.random(), fără dependențe în plus
    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 40) as f32 / (1u64 << 24) as f32
    }

    fn reset(&mut self) {
        self.score = 0.0;
        self.speed = 5.2;
        self.frame = 0;
        self.obstacles.clear();
        self.y = GROUND - TUX_H;
        self.vy = 0.0;
        self.grounded = true;
    }

    /// gameStep: false la game over
    fn step(&mut self) -> bool {
        self.frame += 1;
        self.vy += GRAVITY;
        self.y += self.vy;
        if self.y >= GROUND - TUX_H {
            self.y = GROUND - TUX_H;
            self.vy = 0.0;
            self.grounded = true;
        }
        let speed = self.speed;
        for c in self.clouds.iter_mut() {
            c.0 -= speed * 0.25;
            if c.0 + c.2 < 0.0 {
                c.0 = W + 20.0;
            }
        }
        let min_gap = 230.0 + self.random() * 160.0;
        if self.obstacles.last().is_none_or(|o| W - o.x > min_gap) {
            let tall = self.random() > 0.55;
            self.obstacles.push(Obs {
                x: W + 10.0,
                y: if tall { GROUND - 34.0 } else { GROUND - 24.0 },
                w: if tall { 26.0 } else { 28.0 },
                h: if tall { 34.0 } else { 24.0 },
                bsod: tall,
            });
        }
        let (tx, ty) = (TUX_X, self.y);
        for o in self.obstacles.iter_mut() {
            o.x -= speed;
        }
        // Hitbox ușor iertător (-4px margine)
        let hit = self.obstacles.iter().any(|o| {
            tx + 6.0 < o.x + o.w - 4.0 && tx + TUX_W - 6.0 > o.x + 4.0 && ty + 4.0 < o.y + o.h - 4.0 && ty + TUX_H - 4.0 > o.y + 4.0
        });
        if hit {
            return false;
        }
        self.obstacles.retain(|o| o.x + o.w >= 0.0);
        self.score += 0.15;
        self.speed += 0.0012;
        true
    }
}

fn pad(n: u32) -> String {
    format!("{n:05}")
}

/// Clic pe logo: al cincilea clic la mai puțin de 1,5 s unul de altul deschide jocul
pub fn logo_click(ui: &AppWindow) {
    let open = with_state(|s| {
        let t = &mut s.desk.tux;
        let now = Instant::now();
        if t.last_click.is_some_and(|l| now.duration_since(l) > Duration::from_millis(1500)) {
            t.clicks = 0;
        }
        t.last_click = Some(now);
        t.clicks += 1;
        if t.clicks >= 5 {
            t.clicks = 0;
            return true;
        }
        false
    })
    .unwrap_or(false);
    if open {
        open_game(ui);
    }
}

fn open_game(ui: &AppWindow) {
    let high = crate::ui_settings::load().get(HIGH_KEY).and_then(|v| v.parse().ok()).unwrap_or(0);
    with_state(|s| {
        let t = &mut s.desk.tux;
        t.high = high;
        t.playing = false;
        t.over = false;
        t.seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1;
        t.reset();
    });
    let d = ui.global::<Desk>();
    d.set_add_menu(false);
    d.set_ctx_open(false);
    push(ui);
    d.set_modal("tux".into());
}

fn push(ui: &AppWindow) {
    let d = ui.global::<Desk>();
    let Some((y, leg, obs, clouds, score, high, playing, over)) = with_state(|s| {
        let t = &s.desk.tux;
        let leg = if t.playing && t.grounded { (t.frame as f32 * 0.35).sin() * 3.0 } else { 0.0 };
        let obs: Vec<TuxObs> = t.obstacles.iter().map(|o| TuxObs { x: o.x, y: o.y, w: o.w, h: o.h, bsod: o.bsod }).collect();
        let clouds: Vec<TuxCloud> = t.clouds.iter().map(|c| TuxCloud { x: c.0, y: c.1, w: c.2 }).collect();
        (t.y, leg, obs, clouds, t.score.floor() as u32, t.high, t.playing, t.over)
    }) else {
        return;
    };
    d.set_tux_y(y);
    d.set_tux_leg(leg);
    d.set_tux_obs(ModelRc::new(VecModel::from(obs)));
    d.set_tux_clouds(ModelRc::new(VecModel::from(clouds)));
    d.set_tux_score(pad(score).into());
    d.set_tux_high(pad(high).into());
    d.set_tux_playing(playing);
    d.set_tux_over(over);
}

fn start(ui: &AppWindow) {
    with_state(|s| {
        let t = &mut s.desk.tux;
        t.reset();
        t.playing = true;
        t.over = false;
        t.last = None;
        t.acc = STEP;
    });
    let weak = ui.as_weak();
    let timer_started = with_state(|s| {
        s.desk.tux.timer.start(slint::TimerMode::Repeated, Duration::from_millis(8), move || {
            if let Some(ui) = weak.upgrade() {
                tick(&ui);
            }
        });
    });
    let _ = timer_started;
    push(ui);
}

/// gameLoop: pas fix de 60 pe secundă, indiferent cât de des vine timer-ul
fn tick(ui: &AppWindow) {
    let ended = with_state(|s| {
        let t = &mut s.desk.tux;
        if !t.playing {
            return None;
        }
        let now = Instant::now();
        if let Some(last) = t.last {
            t.acc += (now.duration_since(last).as_secs_f32() * 1000.0).min(250.0);
        }
        t.last = Some(now);
        while t.acc >= STEP {
            t.acc -= STEP;
            if !t.step() {
                t.playing = false;
                t.over = true;
                t.timer.stop();
                let score = t.score.floor() as u32;
                if score > t.high {
                    t.high = score;
                    return Some(Some(score));
                }
                return Some(None);
            }
        }
        None
    })
    .flatten();
    if let Some(new_high) = ended {
        if let Some(h) = new_high {
            let _ = crate::ui_settings::set(HIGH_KEY, Some(&h.to_string()));
        }
    }
    push(ui);
}

fn close(ui: &AppWindow) {
    with_state(|s| {
        s.desk.tux.playing = false;
        s.desk.tux.timer.stop();
    });
    ui.global::<Desk>().set_modal(SharedString::new());
}

pub fn action(ui: &AppWindow, action: &str) {
    match action {
        "close" => close(ui),
        "start" => start(ui),
        // Space / clic / săgeata sus: sare, sau pornește din nou după game over
        "jump" => {
            let playing = with_state(|s| s.desk.tux.playing).unwrap_or(false);
            if !playing {
                return start(ui);
            }
            with_state(|s| {
                let t = &mut s.desk.tux;
                if t.grounded {
                    t.vy = JUMP;
                    t.grounded = false;
                }
            });
        }
        _ => {}
    }
}
