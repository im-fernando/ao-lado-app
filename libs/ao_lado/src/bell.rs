//! A campainha: faz a ordem sair do servidor na hora, em vez de esperar a próxima volta.
//!
//! Numa linha própria fica uma conversa que o servidor só responde quando surge ordem. Ela não traz a
//! ordem: só acorda o trabalho de manutenção, que a busca pelo caminho de sempre. Se ela falhar, tudo
//! continua como era, de tempos em tempos.

use crate::{
    device::{self, Enrollment},
    protocol::{device_request, Transport},
};
use serde::Deserialize;
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Quanto o pedido da espera pode levar. O servidor segura por uns 25 s.
pub const WAIT_LIMIT: Duration = Duration::from_secs(35);

const FIRST_REST: Duration = Duration::from_secs(1);
/// Sem registro para usar: olha o arquivo de novo, e mais nada.
const UNREGISTERED_REST: Duration = Duration::from_secs(10);
const LONGEST_REST: Duration = Duration::from_secs(60);
/// O servidor não conhece a espera: pode passar a conhecer, e não há pressa de descobrir.
const UNKNOWN_REST: Duration = Duration::from_secs(5 * 60);
/// Computador removido: só tenta de novo com outro registro, ou depois disto.
const REMOVED_REST: Duration = Duration::from_secs(60 * 60);
/// Sem ordem e antes disto, não foi o servidor que esperou: algo no caminho respondeu por ele.
const TOO_SOON: Duration = Duration::from_secs(5);

#[derive(Default)]
struct State {
    /// Quantas vezes tocou, até onde o trabalho já ouviu, e até onde já cuidou.
    rung: u64,
    heard: u64,
    served: u64,
    /// O último cuidado trouxe ordem, ou levou resposta.
    useful: bool,
}

/// Quem toca e quem ouve têm cada um a sua cópia.
#[derive(Clone, Default)]
pub struct Bell(Arc<(Mutex<State>, Condvar)>);

impl Bell {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0 .0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Devolve a vez deste toque, para `until_served`.
    pub fn ring(&self) -> u64 {
        let mut state = self.state();
        state.rung += 1;
        self.0 .1.notify_all();
        state.rung
    }

    /// O descanso entre duas voltas: acaba antes se tocar.
    pub fn rest(&self, limit: Duration) {
        let asleep = |state: &mut State| state.rung == state.heard;
        drop(self.0 .1.wait_timeout_while(self.state(), limit, asleep));
    }

    /// Tocou desde a última vez?
    pub(crate) fn hear(&self) -> bool {
        let mut state = self.state();
        let rung = state.rung > state.heard;
        state.heard = state.rung;
        rung
    }

    /// O que se ouviu já foi cuidado.
    pub(crate) fn serve(&self, useful: bool) {
        let mut state = self.state();
        if state.served < state.heard {
            state.served = state.heard;
            state.useful = useful;
            self.0 .1.notify_all();
        }
    }

    /// Enquanto a ordem anterior roda não adianta perguntar por outra. Devolve se valeu a pena.
    fn until_served(&self, turn: u64) -> bool {
        let busy = |state: &mut State| state.served < turn;
        let state = self.0 .1.wait_while(self.state(), busy);
        state.unwrap_or_else(|e| e.into_inner()).useful
    }
}

#[derive(Deserialize)]
struct Answer {
    orders: bool,
}

/// O lado que espera. Chame `turn` sem parar, numa linha só para isto, descansando o que ele disser.
pub struct Doorman {
    path: PathBuf,
    bell: Bell,
    failures: u32,
    /// O registro que o servidor não reconheceu, e quando.
    removed: Option<(String, Instant)>,
}

impl Doorman {
    pub fn new(path: PathBuf, bell: Bell) -> Self {
        Self {
            path,
            bell,
            failures: 0,
            removed: None,
        }
    }

    /// Uma espera inteira. Devolve quanto descansar antes da próxima.
    pub fn turn(&mut self, transport: &impl Transport) -> Duration {
        let Enrollment::Registered(registration) = device::load(&self.path) else {
            return UNREGISTERED_REST;
        };
        if let Some((token, at)) = &self.removed {
            if *token == registration.device_token && at.elapsed() < REMOVED_REST {
                return UNREGISTERED_REST;
            }
            self.removed = None;
        }
        let asked = Instant::now();
        let reply = transport.send(&device_request(&registration, "orders/wait", String::new()));
        let Ok(reply) = reply else {
            return self.failed();
        };
        match reply.status {
            200 => match serde_json::from_str(&reply.body) {
                Ok(Answer { orders: true }) => {
                    let turn = self.bell.ring();
                    if self.bell.until_served(turn) {
                        self.failures = 0;
                        Duration::ZERO
                    } else {
                        // Disse que havia e não havia: repetir na hora seria um laço sem fim.
                        self.failed()
                    }
                }
                Ok(Answer { orders: false }) if asked.elapsed() >= TOO_SOON => {
                    self.failures = 0;
                    Duration::ZERO
                }
                _ => self.failed(),
            },
            401 => {
                self.removed = Some((registration.device_token, Instant::now()));
                UNREGISTERED_REST
            }
            404 | 405 => UNKNOWN_REST,
            _ => self.failed(),
        }
    }

    /// Dobra a cada falha seguida. A sobra espalha os computadores que caíram juntos.
    fn failed(&mut self) -> Duration {
        let rest = (FIRST_REST * 2u32.pow(self.failures.min(6))).min(LONGEST_REST);
        self.failures += 1;
        let chance = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |now| now.subsec_nanos() % 1_000);
        rest / 2 + rest / 2 * chance / 1_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        device::Registration,
        protocol::{Reply, Request},
    };
    use serde_json::Value;
    use std::cell::{Cell, RefCell};

    type Answer = Result<(u16, &'static str), ()>;

    /// Responde na ordem, e a última resposta se repete.
    struct Api {
        answers: RefCell<Vec<Answer>>,
        asked: Cell<usize>,
        takes: Duration,
    }

    fn api(answers: &[Answer]) -> Api {
        Api {
            answers: RefCell::new(answers.iter().rev().copied().collect()),
            asked: Cell::new(0),
            takes: Duration::ZERO,
        }
    }

    impl Transport for Api {
        fn send(&self, request: &Request) -> Result<Reply, String> {
            assert!(request.url.ends_with("/api/devices/orders/wait"));
            assert_eq!(request.method, "POST");
            assert!(request
                .authorization
                .as_deref()
                .unwrap_or("")
                .starts_with("Device "));
            assert!(request.body.is_empty());
            self.asked.set(self.asked.get() + 1);
            std::thread::sleep(self.takes);
            let mut left = self.answers.borrow_mut();
            let answer = if left.len() > 1 {
                left.pop().unwrap()
            } else {
                left[0]
            };
            let (status, body) = answer.map_err(|()| "sem rede".to_owned())?;
            Ok(Reply {
                status,
                body: body.into(),
                cookies: vec![],
            })
        }
    }

    const ORDER: Answer = Ok((200, r#"{"orders":true}"#));
    const NOTHING: Answer = Ok((200, r#"{"orders":false}"#));

    fn register(path: &std::path::Path, token: &str) {
        let sample: Value =
            serde_json::from_str(include_str!("../fixtures/api-ticket.json")).unwrap();
        let registration = Registration {
            api: "https://api.test".into(),
            computer_id: "pc-1".into(),
            device_token: token.into(),
            ticket_public_key: sample["publicKey"].as_str().unwrap().into(),
        };
        device::save(path, &registration).unwrap();
    }

    fn doorman(name: &str, bell: &Bell) -> Doorman {
        let dir = std::env::temp_dir().join(format!("ao-lado-b-{}-{name}", std::process::id()));
        let path = dir.join("registro.json");
        register(&path, "segredo");
        Doorman::new(path, bell.clone())
    }

    /// O trabalho de manutenção: atende cada toque, e diz se havia ordem.
    fn attend(bell: &Bell, times: usize, useful: bool) -> std::thread::JoinHandle<()> {
        let bell = bell.clone();
        std::thread::spawn(move || {
            for _ in 0..times {
                while !bell.hear() {
                    bell.rest(Duration::from_secs(1));
                }
                bell.serve(useful);
            }
        })
    }

    #[test]
    fn tocar_acorda_quem_descansa_e_so_uma_vez() {
        let bell = Bell::default();
        let other = bell.clone();
        let began = Instant::now();
        let ringer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            other.ring();
        });
        bell.rest(Duration::from_secs(20));
        assert!(began.elapsed() < Duration::from_secs(5));
        ringer.join().unwrap();
        assert!(bell.hear());
        assert!(!bell.hear());
        let began = Instant::now();
        bell.rest(Duration::from_millis(60));
        assert!(
            began.elapsed() >= Duration::from_millis(60),
            "já ouviu: volta a descansar"
        );
        bell.ring();
        let began = Instant::now();
        bell.rest(Duration::from_secs(20));
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "tocou antes de descansar"
        );
    }

    #[test]
    fn com_ordem_espera_ela_rodar_e_ja_pergunta_de_novo() {
        let bell = Bell::default();
        let work = attend(&bell, 2, true);
        let mut doorman = doorman("ordem", &bell);
        for _ in 0..2 {
            assert_eq!(doorman.turn(&api(&[ORDER])), Duration::ZERO);
        }
        work.join().unwrap();
    }

    #[test]
    fn o_que_nao_e_espera_nunca_vira_martelo() {
        // Rede fora, proxy que corta, servidor cheio, resposta estranha, "nada" na hora, ordem que não havia.
        let cases: [Answer; 7] = [
            Err(()),
            Ok((502, "")),
            Ok((503, "{}")),
            Ok((409, "{}")),
            Ok((200, "<html>")),
            NOTHING,
            ORDER,
        ];
        for (at, case) in cases.into_iter().enumerate() {
            let bell = Bell::default();
            let work = attend(&bell, if case == ORDER { 9 } else { 0 }, false);
            let mut doorman = doorman(&format!("martelo-{at}"), &bell);
            let api = api(&[case]);
            let rests: Vec<_> = (0..9).map(|_| doorman.turn(&api)).collect();
            assert!(rests[0] >= FIRST_REST / 2, "{case:?}");
            assert!(
                rests[8] >= LONGEST_REST / 2 && rests[8] <= LONGEST_REST,
                "{case:?}"
            );
            let total: Duration = rests.iter().sum();
            assert!(total > Duration::from_secs(90), "{case:?}: {total:?}");
            work.join().unwrap();
        }
    }

    #[test]
    fn servidor_antigo_e_deixado_em_paz() {
        let mut doorman = doorman("antigo", &Bell::default());
        assert_eq!(doorman.turn(&api(&[Ok((404, "{}"))])), UNKNOWN_REST);
    }

    #[test]
    fn computador_removido_para_ate_ter_outro_registro() {
        let mut doorman = doorman("removido", &Bell::default());
        let api = api(&[Ok((401, "{}"))]);
        for _ in 0..5 {
            doorman.turn(&api);
        }
        assert_eq!(api.asked.get(), 1);
        register(&doorman.path, "outro");
        doorman.turn(&api);
        assert_eq!(api.asked.get(), 2);
        std::fs::remove_file(&doorman.path).unwrap();
        assert_eq!(doorman.turn(&api), UNREGISTERED_REST);
        assert_eq!(api.asked.get(), 2, "sem registro não fala com ninguém");
    }

    #[test]
    fn espera_inteira_sem_ordem_emenda_na_outra() {
        let mut doorman = doorman("inteira", &Bell::default());
        let mut slow = api(&[Err(()), NOTHING]);
        doorman.turn(&slow);
        slow.takes = TOO_SOON;
        assert_eq!(doorman.turn(&slow), Duration::ZERO);
        assert_eq!(doorman.failures, 0);
    }
}
