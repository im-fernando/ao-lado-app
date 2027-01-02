//! O reinício da semana: avisa na tela, espera, olha de novo se pode, e só então pede ao Windows.
//!
//! O servidor escolhe a hora. Aqui se confere o que ele não vê a tempo: uma venda ou alguém que entrou
//! enquanto o aviso estava na tela. Nunca à força: o banco tem de fechar direito.

use serde::Serialize;
use std::{
    sync::{
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

/// Quanto o aviso fica na tela.
pub const NOTICE: Duration = Duration::from_secs(5 * 60);
/// Sem venda por este tempo.
pub const CALM: Duration = Duration::from_secs(15 * 60);
/// Depois de o Windows aceitar, nenhuma ordem começa. Passou disto, ele não reiniciou.
const LEAVING: Duration = Duration::from_secs(10 * 60);

pub const TITLE: &str = "Ao Lado";
pub const TEXT: &str = "Este computador vai reiniciar em 5 minutos.\n\n\
    É o reinício da semana, e o sistema volta sozinho. Salve o que estiver fazendo.\n\n\
    Para adiar, aperte Cancelar.";

const UNABLE: &str = "Este computador não sabe reiniciar sozinho.";

/// O que houve com o aviso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Passou o tempo, ou alguém concordou.
    Go,
    Postponed,
    /// Não apareceu na tela de quem está usando.
    Failed(String),
}

/// O sistema por baixo.
pub trait Restarter: Send + Sync {
    /// Espera até `wait`, e volta antes só se alguém adiar. Sem ninguém no Windows, não espera.
    fn warn(&self, title: &str, text: &str, wait: Duration) -> Reply;
    /// Há alguém dentro, pelo Ao Lado.
    fn is_visited(&self) -> bool;
    /// Como quem reinicia pelo menu Iniciar.
    fn restart(&self) -> Result<(), String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Busy {
    /// Vendeu há pouco.
    Selling,
    Visited,
    /// O webPosto está sendo atualizado.
    Updating,
    /// Uma ordem ou leitura está andando.
    Working,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "why", rename_all = "lowercase")]
pub enum Outcome {
    Going,
    Postponed,
    Busy(Busy),
}

struct Notice {
    command_id: String,
    answer: Receiver<Reply>,
}

#[derive(Default)]
pub struct Weekly {
    system: Option<Arc<dyn Restarter>>,
    notice: Option<Notice>,
    left_at: Option<Instant>,
}

impl Weekly {
    pub fn new(system: Arc<dyn Restarter>) -> Self {
        Self {
            system: Some(system),
            ..Self::default()
        }
    }

    pub fn is_visited(&self) -> bool {
        self.system.as_ref().is_some_and(|s| s.is_visited())
    }

    /// O aviso está na tela, ou o Windows já está reiniciando.
    pub fn is_near(&self, now: Instant) -> bool {
        self.notice.is_some() || self.is_leaving(now)
    }

    pub fn is_leaving(&self, now: Instant) -> bool {
        self.left_at
            .is_some_and(|at| now.saturating_duration_since(at) < LEAVING)
    }

    pub fn begin(&mut self, command_id: String) -> Result<(), String> {
        let system = self.system.clone().ok_or(UNABLE)?;
        let (send, answer) = channel();
        // Numa linha própria: são cinco minutos, e o vigia não espera.
        std::thread::Builder::new()
            .name("reinicio-da-semana".to_owned())
            .spawn(move || send.send(system.warn(TITLE, TEXT, NOTICE)).ok())
            .map_err(|_| "Não deu para avisar na tela.".to_owned())?;
        self.notice = Some(Notice { command_id, answer });
        Ok(())
    }

    /// Chame a cada volta: a ordem e o que houve com o aviso dela, quando ele acaba.
    pub fn answered(&mut self) -> Option<(String, Reply)> {
        let reply = match self.notice.as_ref()?.answer.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Reply::Failed("O aviso parou no meio.".to_owned()),
            Ok(reply) => reply,
        };
        Some((self.notice.take()?.command_id, reply))
    }

    pub fn restart(&mut self, now: Instant) -> Result<Outcome, String> {
        let system = self.system.as_ref().ok_or(UNABLE)?;
        system.restart()?;
        self.left_at = Some(now);
        Ok(Outcome::Going)
    }
}
