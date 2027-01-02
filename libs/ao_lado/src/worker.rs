//! O estado vivo deste computador: a hora da API, os passes usados e quem está dentro.

use crate::{
    access::Grant,
    clock::ServerClock,
    device::{self, Enrollment, Registration},
    protocol::{backup_relay, heartbeat, report, Beat, Event, Transport},
    ticket::TicketGate,
};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// A API considera ligado quem falou nos últimos 90 s.
const IDLE_BEAT: Duration = Duration::from_secs(30);
/// Com alguém dentro bate mais vezes: é por aqui que chega a ordem de tirar a pessoa.
const BUSY_BEAT: Duration = Duration::from_secs(5);
/// A tela e os arquivos de umas poucas pessoas. Além disto, a resposta está errada.
const MAX_MEETINGS: usize = 8;
const MAX_PENDING_EVENTS: usize = 1000;

/// Um encontro no repasse do site, para quem não consegue entrar pelo caminho normal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meeting {
    pub relay: String,
    pub code: String,
}

type Closer = Box<dyn Fn() + Send>;

#[derive(Default)]
struct State {
    /// De qual registro são a hora e os passes. Trocou de registro, começa de novo.
    computer_id: String,
    clock: Option<ServerClock>,
    gate: Option<TicketGate>,
    open: HashMap<String, Closer>,
    events: VecDeque<(String, Event)>,
    last_beat: Option<Instant>,
    /// A rede daqui bloqueia o acesso: a ordem de abrir pelo outro lado chega na batida, e não espera 30 s.
    blocked: bool,
}

#[derive(Clone)]
pub struct Host {
    path: PathBuf,
    state: Arc<Mutex<State>>,
}

impl Host {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            state: Arc::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `true` = a única entrada é o passe. Registro ilegível também conta.
    pub fn requires_ticket(&self) -> bool {
        !matches!(device::load(&self.path), Enrollment::None)
    }

    pub fn admit(&self, ticket: &str) -> Result<Grant, String> {
        let registration = match device::load(&self.path) {
            Enrollment::Registered(r) => r,
            _ => return Err("Este computador precisa ser registrado de novo.".into()),
        };
        if ticket.is_empty() {
            return Err("Abra este computador pelo Ao Lado, com a sua conta.".into());
        }
        let key = registration
            .public_key()
            .ok_or("Este computador precisa ser registrado de novo.")?;
        let mut state = self.state();
        if state.computer_id != registration.computer_id {
            return Err("Este computador ainda está se conectando. Tente em instantes.".into());
        }
        let State { clock, gate, .. } = &mut *state;
        let (Some(clock), Some(gate)) = (clock, gate) else {
            return Err("Este computador ainda está se conectando. Tente em instantes.".into());
        };
        gate.admit(ticket, &key, &registration.computer_id, clock.now())
            .map_err(|e| e.message().to_owned())
    }

    /// Chame quando a pessoa entrou de fato. O acesso dura enquanto o retorno existir.
    pub fn open(&self, grant: &Grant, close: impl Fn() + Send + 'static) -> OpenAccess {
        let mut state = self.state();
        state.open.insert(grant.access_id.clone(), Box::new(close));
        // Bate já: se a pessoa perdeu o acesso no meio do caminho, sai em segundos.
        state.last_beat = None;
        drop(state);
        self.push(&grant.access_id, Event::Started);
        OpenAccess {
            host: self.clone(),
            access_id: grant.access_id.clone(),
            finished: false,
        }
    }

    fn push(&self, access_id: &str, event: Event) {
        let mut state = self.state();
        if state.events.len() == MAX_PENDING_EVENTS {
            state.events.pop_front();
        }
        state.events.push_back((access_id.to_owned(), event));
    }

    /// Uma volta do trabalho de fundo. Chame a cada segundo, fora do caminho da conexão: espera a
    /// rede. Devolve os encontros a que este computador precisa ir agora, cada um uma vez.
    pub fn tick(&self, transport: &impl Transport, identity: &str) -> Vec<Meeting> {
        let Enrollment::Registered(registration) = device::load(&self.path) else {
            return vec![];
        };
        self.follow(&registration);
        // Avisos antes da batida: entrar precisa constar antes de perguntar se continua valendo.
        self.flush(transport, &registration);
        self.beat(transport, &registration, identity)
    }

    fn follow(&self, registration: &Registration) {
        let mut state = self.state();
        if state.computer_id != registration.computer_id {
            // Os avisos são do registro antigo, e o novo aparelho não os reconheceria.
            for close in state.open.values() {
                close();
            }
            *state = State {
                computer_id: registration.computer_id.clone(),
                ..State::default()
            };
        }
    }

    fn flush(&self, transport: &impl Transport, registration: &Registration) {
        loop {
            let next = self.state().events.front().cloned();
            let Some((access_id, event)) = next else {
                return;
            };
            if !report(transport, registration, &access_id, event) {
                return;
            }
            let mut state = self.state();
            if state.events.front() == Some(&(access_id, event)) {
                state.events.pop_front();
            }
        }
    }

    fn beat(
        &self,
        transport: &impl Transport,
        registration: &Registration,
        identity: &str,
    ) -> Vec<Meeting> {
        let open: Vec<String> = {
            let mut state = self.state();
            let every = if state.open.is_empty() && !state.blocked {
                IDLE_BEAT
            } else {
                BUSY_BEAT
            };
            if state.last_beat.is_some_and(|at| at.elapsed() < every) {
                return vec![];
            }
            state.last_beat = Some(Instant::now());
            // O limite da API por batida.
            state.open.keys().take(50).cloned().collect()
        };
        let beat = heartbeat(transport, registration, &open, identity);
        let mut state = self.state();
        state.blocked = false;
        match beat {
            Beat::Ok { now, end, backup } => {
                state.clock = Some(ServerClock::new(now));
                state.gate.get_or_insert_with(|| TicketGate::new(now));
                for id in end {
                    if let Some(close) = state.open.get(&id) {
                        close();
                    }
                }
                state.blocked = backup.is_some();
                let relay = backup_relay(registration);
                return relay.map_or(vec![], |relay| {
                    let codes = backup.into_iter().flatten().take(MAX_MEETINGS);
                    codes
                        .map(|code| Meeting {
                            relay: relay.clone(),
                            code,
                        })
                        .collect()
                });
            }
            Beat::Unknown => {
                for close in state.open.values() {
                    close();
                }
            }
            Beat::Unavailable => {}
        }
        vec![]
    }
}

/// Um acesso em andamento. Largar avisa a API que acabou.
pub struct OpenAccess {
    host: Host,
    access_id: String,
    finished: bool,
}

impl OpenAccess {
    pub fn report(&self, event: Event) {
        self.host.push(&self.access_id, event);
    }

    /// Alguém deste lado encerrou.
    pub fn interrupted_locally(&mut self) {
        if !self.finished {
            self.finished = true;
            self.report(Event::InterruptedLocally);
        }
    }
}

impl Drop for OpenAccess {
    fn drop(&mut self) {
        if !self.finished {
            self.report(Event::Ended);
        }
        self.host.state().open.remove(&self.access_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Reply, Request};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Api {
        down: Mutex<bool>,
        beat: Mutex<(u16, String)>,
        seen: Mutex<Vec<String>>,
    }

    impl Transport for Api {
        fn send(&self, request: &Request) -> Result<Reply, String> {
            if *self.down.lock().unwrap() {
                return Err("sem rede".into());
            }
            if request.url.ends_with("/heartbeat") {
                let (status, body) = self.beat.lock().unwrap().clone();
                return Ok(Reply {
                    status,
                    body,
                    cookies: vec![],
                });
            }
            self.seen.lock().unwrap().push(request.body.clone());
            Ok(Reply {
                status: 204,
                body: String::new(),
                cookies: vec![],
            })
        }
    }

    impl Api {
        fn ending(ids: &[&str], now: u64) -> Self {
            let body = serde_json::json!({ "now": now, "endAccessIds": ids }).to_string();
            Self {
                beat: Mutex::new((200, body)),
                ..Self::default()
            }
        }
    }

    struct Pc(Host, PathBuf, serde_json::Value);

    impl Pc {
        fn new(name: &str) -> Self {
            let sample: serde_json::Value =
                serde_json::from_str(include_str!("../fixtures/api-ticket.json")).unwrap();
            let dir = std::env::temp_dir().join(format!("ao-lado-w-{}-{name}", std::process::id()));
            std::fs::remove_dir_all(&dir).ok();
            let path = dir.join("registro.json");
            let registration = Registration {
                api: "https://api.test".into(),
                computer_id: sample["computerId"].as_str().unwrap().into(),
                device_token: "t".into(),
                ticket_public_key: sample["publicKey"].as_str().unwrap().into(),
            };
            device::save(&path, &registration).unwrap();
            Self(Host::new(path), dir, sample)
        }

        fn issued(&self) -> u64 {
            self.2["issuedAt"].as_u64().unwrap()
        }

        fn enter(&self) -> (Grant, Arc<AtomicUsize>, OpenAccess) {
            let grant = self.0.admit(self.2["ticket"].as_str().unwrap()).unwrap();
            let closed = Arc::new(AtomicUsize::new(0));
            let counter = closed.clone();
            let open = self.0.open(&grant, move || {
                counter.fetch_add(1, Ordering::SeqCst);
            });
            (grant, closed, open)
        }
    }

    impl Drop for Pc {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.1).ok();
        }
    }

    #[test]
    fn sem_passe_ou_antes_da_primeira_batida_ninguem_entra() {
        let pc = Pc::new("sem-passe");
        assert!(pc.0.requires_ticket());
        assert!(pc.0.admit("").is_err());
        assert!(pc.0.admit(pc.2["ticket"].as_str().unwrap()).is_err());
        pc.0.tick(&Api::ending(&[], pc.issued()), "chave");
        assert!(pc.0.admit(pc.2["ticket"].as_str().unwrap()).is_ok());
        assert!(pc.0.admit(pc.2["ticket"].as_str().unwrap()).is_err());
    }

    #[test]
    fn computador_sem_registro_nao_pede_passe() {
        assert!(!Host::new("/nao/existe/registro.json".into()).requires_ticket());
    }

    #[test]
    fn a_api_tira_a_pessoa_na_batida() {
        let pc = Pc::new("tira");
        pc.0.tick(&Api::ending(&[], pc.issued()), "chave");
        let (grant, closed, _open) = pc.enter();
        pc.0.tick(&Api::ending(&[&grant.access_id], pc.issued()), "chave");
        assert_eq!(closed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn computador_removido_derruba_quem_esta_dentro_e_rede_fora_nao() {
        let pc = Pc::new("removido");
        pc.0.tick(&Api::ending(&[], pc.issued()), "chave");
        let (_, closed, _open) = pc.enter();
        let api = Api::default();
        *api.down.lock().unwrap() = true;
        pc.0.tick(&api, "chave");
        assert_eq!(closed.load(Ordering::SeqCst), 0);
        *api.down.lock().unwrap() = false;
        *api.beat.lock().unwrap() = (401, String::new());
        pc.0.state().last_beat = None;
        pc.0.tick(&api, "chave");
        assert_eq!(closed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn bloqueado_bate_mais_vezes_e_vai_ao_encontro_uma_vez() {
        let pc = Pc::new("encontro");
        let code = "1b4e28ba-2fa1-41d2-883f-0016d3cca427";
        let answer = |backup: serde_json::Value| {
            let body = serde_json::json!({ "now": 1, "endAccessIds": [], "backup": backup });
            Api {
                beat: Mutex::new((200, body.to_string())),
                ..Api::default()
            }
        };
        let late = |seconds| {
            pc.0.state().last_beat = Instant::now().checked_sub(Duration::from_secs(seconds));
        };
        assert_eq!(
            pc.0.tick(&answer(serde_json::json!([code])), "chave"),
            [Meeting {
                relay: "wss://api.test/ws/relay".into(),
                code: code.into()
            }]
        );
        let again = answer(serde_json::json!([code]));
        assert_eq!(pc.0.tick(&again, "chave"), []);
        late(6);
        assert_eq!(pc.0.tick(&again, "chave").len(), 1);
        // Desbloqueou, ou o servidor não conhece o caminho: volta a ser como sempre foi.
        late(6);
        assert_eq!(pc.0.tick(&Api::ending(&[], 1), "chave"), []);
        late(6);
        assert_eq!(pc.0.tick(&again, "chave"), []);
    }

    #[test]
    fn avisos_esperam_a_rede_e_saem_na_ordem() {
        let pc = Pc::new("avisos");
        pc.0.tick(&Api::ending(&[], pc.issued()), "chave");
        let (_, _, mut open) = pc.enter();
        open.report(Event::ScreenHidden);
        open.interrupted_locally();
        drop(open);
        let api = Api::ending(&[], pc.issued());
        *api.down.lock().unwrap() = true;
        pc.0.tick(&api, "chave");
        *api.down.lock().unwrap() = false;
        pc.0.tick(&api, "chave");
        let seen = api.seen.lock().unwrap();
        assert_eq!(
            *seen,
            [
                r#"{"type":"STARTED"}"#,
                r#"{"type":"SCREEN_HIDDEN"}"#,
                r#"{"type":"INTERRUPTED_LOCALLY"}"#
            ]
        );
    }
}
