// Sunetele de navigare din Big Picture, redate din Rust.
// În AppImage, Web Audio din WebKitGTK trece prin GStreamer, iar pluginurile lui nu sunt în pachet:
// sunetele nu se auzeau deloc (în `tauri dev` mergeau cu GStreamer-ul din sistem). Aici le generăm
// direct (aceeași formă ca înainte: undă triunghiulară, atac de 6 ms, stingere exponențială) și le
// redăm prin rodio / cpal (ALSA pe Linux, deci și PipeWire / PulseAudio prin stratul lor ALSA).
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const RATE: u32 = 48_000;
const PEAK: f32 = 0.05;
const FLOOR: f32 = 0.0001;
const ATTACK: f32 = 0.006;
/// După atâta liniște închidem ieșirea audio, ca să nu ținem dispozitivul ocupat degeaba.
const IDLE_CLOSE: Duration = Duration::from_secs(20);

fn notes(kind: &str) -> &'static [(f32, f32)] {
    match kind {
        "move" => &[(880.0, 0.04)],
        "tab" => &[(700.0, 0.05)],
        "select" => &[(660.0, 0.05), (990.0, 0.08)],
        "back" => &[(560.0, 0.05), (420.0, 0.07)],
        _ => &[],
    }
}

/// Mostrele (mono, 48 kHz) pentru un sunet: notele se suprapun ca în varianta Web Audio
/// (fiecare începe la 75% din durata celei de dinainte).
fn render(kind: &str) -> Vec<f32> {
    let list = notes(kind);
    if list.is_empty() {
        return Vec::new();
    }
    let mut starts = Vec::with_capacity(list.len());
    let mut at = 0.005f32;
    for &(_, dur) in list {
        starts.push(at);
        at += dur * 0.75;
    }
    let end = starts
        .iter()
        .zip(list)
        .map(|(s, (_, d))| s + d + 0.02)
        .fold(0.0f32, f32::max);
    let mut out = vec![0.0f32; (end * RATE as f32).ceil() as usize];
    for (&start, &(freq, dur)) in starts.iter().zip(list) {
        let first = (start * RATE as f32) as usize;
        let len = ((dur + 0.02) * RATE as f32) as usize;
        for i in 0..len {
            let t = i as f32 / RATE as f32;
            let gain = if t < ATTACK {
                FLOOR * (PEAK / FLOOR).powf(t / ATTACK)
            } else if t < dur {
                PEAK * (FLOOR / PEAK).powf((t - ATTACK) / (dur - ATTACK))
            } else {
                FLOOR
            };
            // Undă triunghiulară între -1 și 1
            let phase = (t * freq).fract();
            let tri = 1.0 - 4.0 * (phase - 0.5).abs();
            if let Some(s) = out.get_mut(first + i) {
                *s += tri * gain;
            }
        }
    }
    out
}

fn worker(rx: mpsc::Receiver<String>) {
    // OutputStream nu e Send: stă pe firul ăsta și se deschide la primul sunet
    let mut output: Option<(rodio::OutputStream, rodio::OutputStreamHandle)> = None;
    loop {
        let kind = match rx.recv_timeout(IDLE_CLOSE) {
            Ok(k) => k,
            Err(RecvTimeoutError::Timeout) => {
                output = None;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let samples = render(&kind);
        if samples.is_empty() {
            continue;
        }
        if output.is_none() {
            // Dacă nu există ieșire acum, încercăm din nou la următorul sunet
            output = rodio::OutputStream::try_default().ok();
        }
        let Some((_, handle)) = output.as_ref() else { continue };
        let buf = rodio::buffer::SamplesBuffer::new(1, RATE, samples);
        if handle.play_raw(buf).is_err() {
            // Dispozitivul a dispărut (căști scoase etc.): îl redeschidem data viitoare
            output = None;
        }
    }
}

fn sender() -> &'static Mutex<Option<Sender<String>>> {
    static TX: OnceLock<Mutex<Option<Sender<String>>>> = OnceLock::new();
    TX.get_or_init(|| Mutex::new(None))
}

pub fn play(kind: &str) {
    let Ok(mut guard) = sender().lock() else { return };
    if guard.is_none() {
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("ui-sound".into())
            .spawn(move || worker(rx))
            .is_err()
        {
            return;
        }
        *guard = Some(tx);
    }
    if let Some(tx) = guard.as_ref() {
        if tx.send(kind.to_string()).is_err() {
            *guard = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_known_sounds() {
        for k in ["move", "tab", "select", "back"] {
            let s = render(k);
            assert!(s.len() > RATE as usize / 50, "{k}");
            let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak > 0.02 && peak <= 0.1, "{k}: {peak}");
        }
        assert!(render("nope").is_empty());
    }
}
