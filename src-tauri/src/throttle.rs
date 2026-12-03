//! Limită opțională de viteză pentru descărcările făcute direct de NexusDeck
//! (instalatoarele GOG, runnerii GE-Proton). Limita e globală și se poate schimba în timpul
//! unei descărcări; 0 = nelimitat.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static LIMIT_BYTES_PER_SEC: AtomicU64 = AtomicU64::new(0);

pub fn set_limit(bytes_per_sec: u64) {
    LIMIT_BYTES_PER_SEC.store(bytes_per_sec, Ordering::Relaxed);
}

pub fn limit() -> u64 {
    LIMIT_BYTES_PER_SEC.load(Ordering::Relaxed)
}

pub struct Throttle {
    window_start: Instant,
    window_bytes: u64,
    window_limit: u64,
}

impl Default for Throttle {
    fn default() -> Self {
        Self::new()
    }
}

impl Throttle {
    pub fn new() -> Self {
        Self { window_start: Instant::now(), window_bytes: 0, window_limit: limit() }
    }

    /// Cât trebuie așteptat după ce s-au primit `n` octeți, ca media să nu depășească limita.
    fn delay_after(&mut self, n: u64) -> Option<Duration> {
        let limit = limit();
        // Limită schimbată sau fereastră veche: o luăm de la capăt (fără „recuperarea” unei pauze)
        if limit != self.window_limit || self.window_start.elapsed() > Duration::from_secs(3) {
            self.window_start = Instant::now();
            self.window_bytes = 0;
            self.window_limit = limit;
        }
        if limit == 0 {
            return None;
        }
        self.window_bytes += n;
        let expected = Duration::from_secs_f64(self.window_bytes as f64 / limit as f64);
        let elapsed = self.window_start.elapsed();
        (expected > elapsed).then(|| expected - elapsed)
    }

    /// Apelat după fiecare bucată primită; doarme (în pool-ul blocant, nu pe un worker async).
    pub async fn after_chunk(&mut self, n: usize) {
        if let Some(d) = self.delay_after(n as u64) {
            let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(d)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttle_delays_only_when_over_the_limit() {
        set_limit(0);
        let mut t = Throttle::new();
        assert!(t.delay_after(10_000_000).is_none());

        set_limit(1_000_000);
        let mut t = Throttle::new();
        let d = t.delay_after(2_000_000).unwrap();
        assert!(d > Duration::from_millis(1900) && d <= Duration::from_secs(2));
        set_limit(0);
    }
}
