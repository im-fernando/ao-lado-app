//! A hora da API. Relógio de computador de cliente vive errado, e o passe vale 60 segundos.

use std::time::{Duration, Instant};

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

/// Menos que isto não atrapalha ninguém, e parte da diferença é a própria rede.
pub const TOLERATED: i64 = 20_000;
/// Resposta mais demorada que isto não serve de relógio.
pub const SLOW: Duration = Duration::from_secs(3);
/// Não deu para acertar: nova tentativa só depois disto.
pub const AGAIN: Duration = Duration::from_secs(60 * 60);

/// A hora errada do computador do posto recusa nota, trava caixa e PIX. Compara com a da API.
#[derive(Debug, Default)]
pub struct Watchmaker {
    seen_wrong: bool,
    failed_at: Option<Instant>,
}

impl Watchmaker {
    /// Quantos milissegundos o computador está adiantado, quando é hora de acertar. Precisa ver o
    /// erro duas vezes seguidas: uma resposta estranha não muda o relógio de ninguém.
    pub fn error(&mut self, local: i64, server: i64, took: Duration, now: Instant) -> Option<i64> {
        if took > SLOW {
            return None;
        }
        let ahead = local - server;
        if ahead.abs() < TOLERATED {
            self.seen_wrong = false;
            self.failed_at = None;
            return None;
        }
        let waiting = self
            .failed_at
            .is_some_and(|at| now.duration_since(at) < AGAIN);
        let again = std::mem::replace(&mut self.seen_wrong, true);
        (again && !waiting).then_some(ahead)
    }

    pub fn tried(&mut self, ok: bool, now: Instant) {
        self.seen_wrong = false;
        self.failed_at = (!ok).then_some(now);
    }

    pub fn has_failed(&self) -> bool {
        self.failed_at.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_acerta_o_que_viu_errado_duas_vezes() {
        let now = Instant::now();
        let quick = Duration::from_millis(200);
        let mut w = Watchmaker::default();
        assert_eq!(w.error(1_000_000, 1_005_000, quick, now), None);
        // Dois minutos atrasado: a primeira vez só anota.
        assert_eq!(w.error(1_000_000, 1_120_000, quick, now), None);
        assert_eq!(w.error(1_000_000, 1_120_000, quick, now), Some(-120_000));
        // Entre as duas, uma certa: começa de novo. E resposta lenta não conta.
        w.tried(true, now);
        assert_eq!(w.error(1_120_000, 1_000_000, quick, now), None);
        assert_eq!(w.error(1_000_000, 1_000_000, quick, now), None);
        assert_eq!(w.error(1_120_000, 1_000_000, quick, now), None);
        assert_eq!(
            w.error(1_120_000, 1_000_000, Duration::from_secs(5), now),
            None
        );
        assert_eq!(w.error(1_120_000, 1_000_000, quick, now), Some(120_000));
        // Não deu: não fica tentando a cada dez segundos.
        w.tried(false, now);
        for _ in 0..3 {
            assert_eq!(w.error(1_120_000, 1_000_000, quick, now), None);
        }
        assert!(w.error(1_120_000, 1_000_000, quick, now + AGAIN).is_some());
    }
}
