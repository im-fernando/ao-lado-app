//! Traduz as capacidades do passe para o que o motor sabe ligar e desligar.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    See,
    Draw,
    Control,
    SendFiles,
    TakeFiles,
    ManageDevice,
}

impl Capability {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "see" => Self::See,
            "draw" => Self::Draw,
            "control" => Self::Control,
            "send-files" => Self::SendFiles,
            "take-files" => Self::TakeFiles,
            "manage-device" => Self::ManageDevice,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Grant {
    pub access_id: String,
    pub person: String,
    pub organization: String,
    pub capabilities: Vec<Capability>,
    pub reserved: bool,
}

/// O tipo de conexão que o RustDesk abre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    Screen,
    Files,
    /// Câmera, terminal e túnel: existem no RustDesk e nenhum papel daqui dá.
    Other,
}

/// O que se pede dentro da janela de arquivos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRequest {
    /// De quem entra para este computador.
    Send,
    /// Deste computador para quem entra.
    Take,
    /// Apagar ou renomear o que já está aqui.
    Change,
    List,
}

/// Todas as chaves do motor. Estrutura, e não lista do que liga: chave esquecida não compila.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switches {
    pub keyboard: bool,
    pub clipboard: bool,
    pub audio: bool,
    pub file_session: bool,
    /// Copiar e colar arquivo vale nos dois sentidos de uma vez.
    pub file_clipboard: bool,
    pub restart: bool,
    pub block_input: bool,
    pub privacy_mode: bool,
    pub change_settings: bool,
}

impl Grant {
    pub fn can(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    pub fn allows(&self, kind: SessionKind) -> bool {
        match kind {
            SessionKind::Screen => self.can(Capability::See),
            SessionKind::Files => self.switches().file_session,
            SessionKind::Other => false,
        }
    }

    pub fn allows_file(&self, request: FileRequest) -> bool {
        let send = self.can(Capability::SendFiles);
        let take = self.can(Capability::TakeFiles);
        match request {
            FileRequest::Send => send,
            FileRequest::Take => take,
            FileRequest::Change => send && take,
            FileRequest::List => send || take,
        }
    }

    pub fn switches(&self) -> Switches {
        let control = self.can(Capability::Control);
        let send = self.can(Capability::SendFiles);
        let take = self.can(Capability::TakeFiles);
        let manage = self.can(Capability::ManageDevice);
        Switches {
            keyboard: control,
            clipboard: control,
            audio: self.can(Capability::See),
            file_session: send || take,
            file_clipboard: control && send && take,
            restart: manage,
            // Esconder a tela de quem não pode nem mexer no mouse só serviria para espionar.
            block_input: self.reserved && control,
            privacy_mode: self.reserved && control,
            change_settings: manage,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Capability::*;

    fn grant(capabilities: &[Capability], reserved: bool) -> Grant {
        Grant {
            access_id: "a".into(),
            person: "p".into(),
            organization: "o".into(),
            capabilities: capabilities.to_vec(),
            reserved,
        }
    }

    #[test]
    fn so_ver_olha_e_nao_mexe_em_nada() {
        let g = grant(&[See, Draw], true);
        assert!(g.allows(SessionKind::Screen));
        assert!(!g.allows(SessionKind::Files));
        let on = Switches {
            keyboard: false,
            clipboard: false,
            audio: true,
            file_session: false,
            file_clipboard: false,
            restart: false,
            block_input: false,
            privacy_mode: false,
            change_settings: false,
        };
        assert_eq!(g.switches(), on);
    }

    #[test]
    fn suporte_manda_arquivo_e_nao_leva_nem_apaga() {
        let g = grant(&[See, Draw, Control, SendFiles], false);
        assert!(g.allows_file(FileRequest::Send) && g.allows_file(FileRequest::List));
        assert!(!g.allows_file(FileRequest::Take) && !g.allows_file(FileRequest::Change));
        // Pela área de transferência o arquivo também sairia.
        assert!(!g.switches().file_clipboard);
        assert!(g.switches().keyboard && !g.switches().restart);
    }

    #[test]
    fn so_arquivos_nao_ve_a_tela() {
        let g = grant(&[SendFiles, TakeFiles], false);
        assert!(!g.allows(SessionKind::Screen) && g.allows(SessionKind::Files));
        assert!(!g.switches().audio);
    }

    #[test]
    fn servico_reservado_so_com_a_marca() {
        let all = [See, Draw, Control, SendFiles, TakeFiles, ManageDevice];
        assert!(!grant(&all, false).switches().privacy_mode);
        let reserved = grant(&all, true).switches();
        assert!(reserved.privacy_mode && reserved.block_input);
    }

    #[test]
    fn camera_terminal_e_tunel_ninguem_abre() {
        let all = [See, Draw, Control, SendFiles, TakeFiles, ManageDevice];
        assert!(!grant(&all, true).allows(SessionKind::Other));
    }
}
