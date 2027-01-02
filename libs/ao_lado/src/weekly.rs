//! O reinício da semana: avisa na tela, espera, olha de novo se pode, e só então pede ao Windows.
//!
//! O servidor escolhe a hora. Aqui se confere o que ele não vê a tempo: uma venda ou alguém que entrou
//! enquanto o aviso estava na tela. O Windows nunca é forçado: o banco tem de fechar direito. Só o PDV é
//! encerrado, porque ele não fecha quando o Windows pede, e seguraria tudo.

use crate::station;
use serde::Serialize;
use std::{
    path::Path,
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
/// Com alguém ainda dentro do Windows depois disto, um programa aberto segurou.
const HELD: Duration = Duration::from_secs(3 * 60);
/// Quanto o PDV tem para fechar por bem.
const PATIENCE: Duration = Duration::from_secs(5);

pub const TITLE: &str = "Ao Lado";
pub const TEXT: &str = "Este computador vai reiniciar em 5 minutos.\n\n\
    Se o PDV estiver aberto, ele vai ser fechado. Termine o que estiver fazendo.\n\n\
    Quando o computador voltar, abra o PDV.\n\n\
    Para adiar, aperte Cancelar.";
pub const HELD_TEXT: &str = "O PDV foi fechado, e o computador não reiniciou.\n\n\
    Abra o PDV para voltar a vender.";

/// O que a pessoa do posto lê depois que a equipe fecha o PDV daqui.
pub const CLOSED_TEXT: &str = "O PDV estava travado e foi fechado pelo suporte.\n\n\
    Abra o PDV para voltar a vender.";

const STUCK: &str = "O PDV não fechou.";
const UNABLE: &str = "Este computador não sabe reiniciar sozinho.";

/// O que houve com o aviso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Passou o tempo.
    Go,
    /// Alguém concordou, e o tempo passou.
    Agreed,
    Postponed,
    /// Não apareceu na tela de quem está usando.
    Failed(String),
}

/// Um programa aberto, e o arquivo de onde ele veio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    pub path: String,
}

/// O sistema por baixo.
pub trait Restarter: Send + Sync {
    /// Espera até `wait`, e volta antes só se alguém adiar. Sem ninguém no Windows, não espera.
    fn warn(&self, title: &str, text: &str, wait: Duration) -> Reply;
    /// Há alguém dentro, pelo Ao Lado.
    fn is_visited(&self) -> bool;
    /// Como quem reinicia pelo menu Iniciar.
    fn restart(&self) -> Result<(), String>;
    /// Os abertos com este nome de arquivo. Sem saber de que pasta, fica de fora.
    fn running(&self, program: &str) -> Vec<Running>;
    /// Como quem aperta o X.
    fn ask_to_close(&self, program: &Running);
    /// Como o Gerenciador de Tarefas. Confere de novo que ainda é o mesmo programa.
    fn end(&self, program: &Running);
    /// Alguém ainda está com o Windows aberto: ele não chegou a sair.
    fn is_in_use(&self) -> bool;
    /// Desiste do reinício, se o Windows ainda deixar.
    fn give_up(&self);
    /// Deixa um recado na tela, sem esperar resposta.
    fn tell(&self, title: &str, text: &str);
    fn patience(&self) -> Duration {
        PATIENCE
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Busy {
    /// Vendeu há pouco, ou há uma venda na tela.
    Selling,
    /// Uma tela aberta no PDV.
    Screen,
    /// Tecla ou mouse há pouco.
    Typing,
    /// O PDV escreveu algo que ninguém sabe o que é.
    Unsure,
    Visited,
    /// O webPosto está sendo atualizado.
    Updating,
    /// Uma ordem ou leitura está andando.
    Working,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Outcome {
    Going {
        /// Havia um PDV aberto, e ele foi fechado.
        #[serde(rename = "pdvClosed", skip_serializing_if = "std::ops::Not::not")]
        pdv_closed: bool,
    },
    Postponed,
    Busy {
        why: Busy,
    },
    /// O PDV já tinha fechado, e o Windows não aceitou reiniciar.
    Held,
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
    pdv_closed: bool,
}

/// O PDV do webPosto, e nenhum outro: o nome inteiro do programa, dentro da pasta dele.
pub(crate) fn is_pdv(path: &str, root: &Path) -> bool {
    let pieces = |path: &str| -> Vec<String> {
        path.trim_start_matches(r"\\?\")
            .split(['\\', '/'])
            .filter(|piece| !piece.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let (path, root) = (pieces(path), pieces(&root.to_string_lossy()));
    let name = path.last().map(String::as_str).unwrap_or_default();
    !root.is_empty()
        && path.len() > root.len()
        && path.starts_with(&root)
        && !path.iter().any(|piece| piece == "..")
        && pdv_programs().contains(&name)
}

fn pdv_programs() -> &'static [&'static str] {
    station::part("pdv").map_or(&[], |part| part.programs)
}

fn open_pdvs(system: &dyn Restarter, root: &Path) -> Vec<Running> {
    pdv_programs()
        .iter()
        .flat_map(|name| system.running(name))
        .filter(|program| is_pdv(&program.path, root))
        .collect()
}

/// Por bem, e depois de uns segundos à força. Verdadeiro: havia um aberto.
fn close_pdv(system: &dyn Restarter, root: &Path) -> Result<bool, String> {
    let mut open = open_pdvs(system, root);
    if open.is_empty() {
        return Ok(false);
    }
    for program in &open {
        system.ask_to_close(program);
    }
    let until = Instant::now() + system.patience();
    loop {
        open = open_pdvs(system, root);
        if open.is_empty() {
            return Ok(true);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(Duration::from_millis(250)));
    }
    for program in &open {
        system.end(program);
    }
    if open_pdvs(system, root).is_empty() {
        Ok(true)
    } else {
        Err(STUCK.to_owned())
    }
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

    /// `root` é a pasta do webPosto. Chame logo depois de conferir que pode.
    pub fn restart(&mut self, now: Instant, root: Option<&Path>) -> Result<Outcome, String> {
        let system = self.system.clone().ok_or(UNABLE)?;
        let pdv_closed = match root {
            Some(root) => close_pdv(system.as_ref(), root)
                .map_err(|why| format!("{why} O computador não reiniciou."))?,
            None => false,
        };
        if let Err(why) = system.restart() {
            if !pdv_closed {
                return Err(why);
            }
            system.tell(TITLE, HELD_TEXT);
            return Ok(Outcome::Held);
        }
        self.left_at = Some(now);
        self.pdv_closed = pdv_closed;
        Ok(Outcome::Going { pdv_closed })
    }

    /// Fecha o PDV travado, e mais nada. Só por ordem de uma pessoa: venda aberta na tela se perde.
    ///
    /// Como no reinício, ninguém o abre daqui: o atalho, a pasta de início e a permissão são os de quem
    /// está no posto, e o aviso na tela pede para abrir.
    pub fn close_pdv(&self, root: &Path) -> Result<String, String> {
        let system = self
            .system
            .as_deref()
            .ok_or("Isto só funciona no Windows.")?;
        if !close_pdv(system, root)? {
            return Err("O PDV não está aberto neste computador.".to_owned());
        }
        system.tell(TITLE, CLOSED_TEXT);
        Ok("PDV fechado. Peça para abrirem de novo no posto.".to_owned())
    }

    /// Chame a cada volta. O Windows aceitou e continua aberto: desiste, e pede para abrirem o PDV.
    ///
    /// Ninguém abre o PDV daqui: não se sabe com que atalho e permissão ele foi aberto, e o Windows ainda
    /// pode estar esperando alguém fechar o outro programa.
    pub fn check_left(&mut self, now: Instant, root: Option<&Path>) {
        let Some((at, system)) = self.left_at.zip(self.system.clone()) else {
            return;
        };
        let waited = now.saturating_duration_since(at);
        // Sem ninguém dentro, ele está mesmo saindo, e uma atualização do Windows demora.
        if waited < HELD || (waited < LEAVING && !system.is_in_use()) {
            return;
        }
        self.left_at = None;
        system.give_up();
        let is_closed = root.map_or(true, |root| open_pdvs(system.as_ref(), root).is_empty());
        if std::mem::take(&mut self.pdv_closed) && is_closed {
            system.tell(TITLE, HELD_TEXT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_o_pdv_de_dentro_da_pasta_do_webposto() {
        let root = Path::new(r"C:\Quality");
        for path in [
            r"C:\Quality\QualityPDV_PAF.exe",
            r"c:\quality\PDV\qualitypdv_paf.EXE",
            r"\\?\C:\Quality\PDV\QualityPDV_PAF.exe",
        ] {
            assert!(is_pdv(path, root), "{path}");
        }
        for path in [
            "",
            "QualityPDV_PAF.exe",
            r"C:\Quality",
            r"C:\Quality2\QualityPDV_PAF.exe",
            r"D:\Quality\QualityPDV_PAF.exe",
            r"C:\Users\x\Quality\QualityPDV_PAF.exe",
            r"C:\Quality\..\x\QualityPDV_PAF.exe",
            r"C:\Quality\PDV\QualityPDV_PAF.exe.bak",
            r"C:\Quality\PDV\QualityPDV_PAF2.exe",
            r"C:\Quality\PDV\Atualizar_QualityPDV_PAF.exe",
            r"C:\Quality\QualityPDV_PAF.exe\outro.exe",
            r"C:\Quality\Services\webPostoFiscalServer.exe",
            r"C:\Quality\PostgreSQL\bin\postgres.exe",
        ] {
            assert!(!is_pdv(path, root), "{path}");
        }
        assert!(!is_pdv(r"C:\Quality\QualityPDV_PAF.exe", Path::new("")));
    }

    #[test]
    fn o_aviso_diz_que_o_pdv_fecha() {
        assert!(TEXT.contains("PDV") && TEXT.contains("Cancelar"));
        // Uma janela do Windows, lida de longe.
        assert!(TEXT.chars().count() < 250);
    }
}
