//! Limite d'essais (connexion, inscription), gardée en mémoire.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub struct Limiter {
    seen: Mutex<HashMap<String, (u32, Instant)>>,
}

impl Limiter {
    /// Compte un essai pour `key` ; faux au-delà de `max` dans la fenêtre de 15 minutes.
    pub fn allow(&self, key: &str, max: u32) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if seen.len() > 50_000 {
            seen.retain(|_, (_, at)| now.duration_since(*at) < WINDOW);
        }
        let entry = seen.entry(key.to_owned()).or_insert((0, now));
        if now.duration_since(entry.1) >= WINDOW {
            *entry = (0, now);
        }
        entry.0 += 1;
        entry.0 <= max
    }

    /// Oublie les essais de `key` (connexion réussie).
    pub fn forget(&self, key: &str) {
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }
}
