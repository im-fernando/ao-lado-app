//! A hora da API. Relógio de computador de cliente vive errado, e o passe vale 60 segundos.

use std::time::Instant;

#[derive(Debug, Clone, Copy)]
pub struct ServerClock {
    unix: u64,
    at: Instant,
}

impl ServerClock {
    pub fn new(unix: u64) -> Self {
        Self {
            unix,
            at: Instant::now(),
        }
    }

    /// Anda pelo relógio interno: mudar a hora do Windows não muda esta.
    pub fn now(&self) -> u64 {
        self.unix + self.at.elapsed().as_secs()
    }
}
