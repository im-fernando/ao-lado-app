//! Por que este computador tinha desligado, lido do registro do Windows depois que ele liga.
//!
//! Só olha, e uma vez. O nome de quem pediu para desligar está no registro, e não sai daqui.

use crate::network::{between, epoch};
use serde::Serialize;
use std::{
    sync::{
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

/// Ligando, o disco já tem trabalho demais, e o registro ainda está sendo escrito.
const SETTLED: Duration = Duration::from_secs(90);
const AGAIN: Duration = Duration::from_secs(60);
const TRIES: u32 = 3;
/// Quanto antes de ligar se procura quem pediu: cabe um feriado desligado.
const BEFORE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// A hora em que ligou, pela conta daqui e pelo registro. O relógio pode ter sido acertado entre as duas.
const NEAR: i64 = 5 * 60;

/// O sistema por baixo.
pub trait BootLog: Send + Sync {
    /// Há quanto tempo está ligado. Não depende do relógio.
    fn up(&self) -> Duration;
    /// Os eventos de ligar e desligar, em XML. `None`: não deu para ler.
    fn events(&self, within: Duration) -> Option<String>;
}

/// O que se pede ao registro do Windows.
pub fn query(within: Duration) -> String {
    format!(
        "*[System[((Provider[@Name='Microsoft-Windows-Kernel-General'] and EventID=12) or \
         (Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41) or \
         (Provider[@Name='EventLog'] and (EventID=6006 or EventID=6008)) or \
         (Provider[@Name='User32' or @Name='USER32'] and EventID=1074)) and \
         TimeCreated[timediff(@SystemTime) <= {}]]]",
        within.as_millis()
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// Sem avisar: energia, tomada, fonte, ou travou.
    Sudden,
    /// Seguraram o botão de ligar.
    Button,
    BlueScreen,
    Person,
    /// Para atualizar.
    Windows,
    Program,
    /// Desligou direito, e não se sabe quem pediu.
    Shutdown,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Why {
    reason: Reason,
    /// Só o nome do arquivo: o caminho pode trazer o nome da pessoa.
    #[serde(skip_serializing_if = "Option::is_none")]
    program: Option<String>,
}

impl From<Reason> for Why {
    fn from(reason: Reason) -> Self {
        Self {
            reason,
            program: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Em segundos.
    up: u64,
    /// Sem isto, ainda se está lendo.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    why: Option<Why>,
}

struct Event<'a> {
    id: u32,
    at: i64,
    data: Vec<(&'a str, &'a str)>,
}

impl Event<'_> {
    /// Preenchido, e diferente de zero.
    fn has(&self, name: &str) -> bool {
        self.data.iter().any(|(key, value)| {
            let digits = value.trim_start_matches("0x");
            *key == name && !digits.trim_matches('0').is_empty()
        })
    }
}

fn events(xml: &str) -> Vec<Event<'_>> {
    xml.split("<Event ")
        .skip(1)
        .filter_map(|event| {
            let id = event.split_once("<EventID")?.1.split_once('>')?.1;
            let at = between(event, "SystemTime='", "'")
                .or_else(|| between(event, "SystemTime=\"", "\""))
                .and_then(epoch)?;
            let data = event
                .split("<Data")
                .skip(1)
                .filter_map(|rest| {
                    let (head, rest) = rest.split_once('>')?;
                    let name = head.split(['\'', '"']).nth(1).unwrap_or_default();
                    let empty = head.ends_with('/');
                    let value = rest.split('<').next().filter(|_| !empty);
                    Some((name, value.unwrap_or_default().trim()))
                })
                .collect();
            Some(Event {
                id: id.split('<').next()?.trim().parse().ok()?,
                at,
                data,
            })
        })
        .collect()
}

/// `boot`: quando ligou, em segundos desde 1970. `None`: o registro não diz.
pub fn why(xml: &str, boot: i64) -> Option<Why> {
    let events = events(xml);
    let boots = || events.iter().filter(|e| e.id == 12).map(|e| e.at);
    let start = boots()
        .filter(|at| (at - boot).abs() <= NEAR)
        .min_by_key(|at| (at - boot).abs())?;
    let previous = boots().filter(|at| *at < start).max().unwrap_or(i64::MIN);

    // O Windows só descobre que caiu quando liga de novo. A folga é a da ordem entre os dois registros.
    let after = |id: u32| events.iter().find(|e| e.id == id && e.at >= start - 2);
    if let Some(fall) = after(41) {
        return Some(
            if fall.has("BugcheckCode") {
                Reason::BlueScreen
            } else if fall.has("PowerButtonTimestamp") {
                Reason::Button
            } else {
                Reason::Sudden
            }
            .into(),
        );
    }
    if after(6008).is_some() {
        return Some(Reason::Sudden.into());
    }
    let last = |id: u32| {
        events
            .iter()
            .filter(|e| e.id == id && e.at > previous && e.at <= start)
            .max_by_key(|e| e.at)
    };
    if let Some(asked) = last(1074) {
        return Some(who(asked));
    }
    last(6006).map(|_| Reason::Shutdown.into())
}

fn who(asked: &Event) -> Why {
    let text = |at: usize| asked.data.get(at).map_or("", |(_, value)| *value);
    // "C:\Windows\system32\winlogon.exe (NOME-DO-COMPUTADOR)"
    let file = text(0).split(['\\', '/']).last().unwrap_or_default();
    let file = file.split(" (").next().unwrap_or_default().trim();
    let name = file.to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    let code = u32::from_str_radix(text(3).trim_start_matches("0x"), 16).unwrap_or(0);

    const UPDATERS: [&str; 7] = [
        "trustedinstaller",
        "tiworker",
        "mousocoreworker",
        "usoclient",
        "musnotification",
        "wuauclt",
        "setuphost",
    ];
    // O menu Iniciar muda de programa a cada versão do Windows.
    const PEOPLE: [&str; 10] = [
        "winlogon",
        "logonui",
        "explorer",
        "runtimebroker",
        "sihost",
        "startmenuexperiencehost",
        "shellexperiencehost",
        "searchui",
        "searchapp",
        "searchhost",
    ];
    // Sistema operacional, para instalar, subir de versão ou corrigir.
    let updates = code & 0x00ff_0000 == 0x0002_0000
        && [0x2, 0x3, 0x10, 0x11, 0x12].contains(&(code & 0xffff));
    if updates || UPDATERS.contains(&name) {
        return Reason::Windows.into();
    }
    if PEOPLE.contains(&name) {
        return Reason::Person.into();
    }
    // Programas do Windows que só repassam o pedido de outro.
    if ["", "svchost", "wininit", "system"].contains(&name) {
        return Reason::Shutdown.into();
    }
    Why {
        reason: Reason::Program,
        program: Some(file.to_owned()),
    }
}

pub struct Boots {
    log: Arc<dyn BootLog>,
    reading: Option<Receiver<Option<Why>>>,
    last: Option<Instant>,
    tries: u32,
    why: Option<Why>,
    /// Há um motivo que a API ainda não ouviu.
    news: bool,
}

impl Boots {
    pub fn new(log: Arc<dyn BootLog>) -> Self {
        Self {
            log,
            reading: None,
            last: None,
            tries: 0,
            why: None,
            news: false,
        }
    }

    /// Chame a cada volta. `time`: a hora daqui, em milissegundos.
    pub fn turn(&mut self, now: Instant, time: i64) {
        if let Some(reading) = &self.reading {
            let found = match reading.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => None,
                Ok(found) => found,
            };
            self.reading = None;
            self.why = found.or_else(|| (self.tries >= TRIES).then(|| Reason::Unknown.into()));
            self.news = self.why.is_some();
        }
        let waiting = self
            .last
            .is_some_and(|at| now.saturating_duration_since(at) < AGAIN);
        if self.why.is_some() || waiting {
            return;
        }
        let up = self.log.up();
        if up < SETTLED {
            return;
        }
        self.last = Some(now);
        self.tries += 1;
        let boot = time / 1_000 - up.as_secs() as i64;
        let (send, reading) = channel();
        let log = self.log.clone();
        // Numa linha própria: o registro pode demorar, e o vigia não espera. Sem a linha, `send` se
        // perde, e a próxima volta conta como não lido.
        std::thread::Builder::new()
            .name("partida".to_owned())
            .spawn(move || {
                let found = log.events(up + BEFORE).and_then(|xml| why(&xml, boot));
                send.send(found).ok();
            })
            .ok();
        self.reading = Some(reading);
    }

    /// `due`: vai junto com o retrato do computador. Fora dele, só com motivo novo.
    pub fn report(&self, due: bool) -> Option<Report> {
        (due || self.news).then(|| Report {
            up: self.log.up().as_secs(),
            why: self.why.clone(),
        })
    }

    /// A API respondeu à volta em que isto foi.
    pub fn heard(&mut self) {
        self.news = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    /// 01/01/2027, 17:26 em Brasília.
    const BOOT: &str = "2027-01-01T20:26";

    fn event(id: u32, time: &str, data: &str) -> String {
        format!(
            "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System>\
             <Provider Name='X'/><EventID Qualifiers='32768'>{id}</EventID>\
             <TimeCreated SystemTime='{time}:01.1234567Z'/><EventRecordID>1</EventRecordID>\
             <Computer>SERVIDOR</Computer></System><EventData>{data}</EventData></Event>\r\n"
        )
    }

    fn asked(process: &str, code: &str) -> String {
        event(
            1074,
            "2027-01-01T20:20",
            &format!(
                "<Data Name='param1'>{process} (SERVIDOR)</Data><Data Name='param2'>SERVIDOR</Data>\
                 <Data Name='param3'>Outro</Data><Data Name='param4'>{code}</Data>\
                 <Data Name='param5'>reiniciar</Data><Data Name='param6'/>\
                 <Data Name='param7'>SERVIDOR\\fulano</Data>"
            ),
        )
    }

    fn fall(bugcheck: &str, button: &str) -> String {
        event(
            41,
            BOOT,
            &format!(
                "<Data Name='BugcheckCode'>{bugcheck}</Data><Data Name='SleepInProgress'>0</Data>\
                 <Data Name='PowerButtonTimestamp'>{button}</Data>"
            ),
        )
    }

    fn told(list: &[String]) -> Option<serde_json::Value> {
        let boot = epoch("2027-01-01T20:26:00").unwrap();
        let start = event(12, BOOT, "<Data Name='MajorVersion'>10</Data>");
        why(&format!("{start}{}", list.concat()), boot).map(|w| json!(w))
    }

    #[test]
    fn caiu_sem_avisar_e_o_que_o_windows_sabe_da_queda() {
        let stopped = event(6008, BOOT, "<Data>17:20:31</Data><Data>01/01/2027</Data>");
        assert_eq!(told(&[fall("0", "0")]), Some(json!({"reason": "sudden"})));
        assert_eq!(told(&[stopped]), Some(json!({"reason": "sudden"})));
        assert_eq!(
            told(&[fall("0", "132539612345678901")]),
            Some(json!({"reason": "button"}))
        );
        assert_eq!(
            told(&[fall("209", "0")]),
            Some(json!({"reason": "blue-screen"}))
        );
        // Pediram para reiniciar, e ele caiu no meio.
        let person = asked(r"C:\Windows\system32\winlogon.exe", "0x500ff");
        assert_eq!(
            told(&[fall("0", "0"), person]),
            Some(json!({"reason": "sudden"}))
        );
    }

    #[test]
    fn quem_pediu_sem_dizer_o_nome_da_pessoa() {
        let cases = [
            (r"C:\Windows\system32\winlogon.exe", "0x500ff", "person"),
            (
                r"C:\Windows\SystemApps\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\StartMenuExperienceHost.exe",
                "0x0",
                "person",
            ),
            (r"C:\Windows\system32\svchost.exe", "0x80020010", "windows"),
            (
                r"C:\Windows\uus\AMD64\MoUsoCoreWorker.exe",
                "0x80020010",
                "windows",
            ),
            (
                r"C:\Windows\servicing\TrustedInstaller.exe",
                "0x80020003",
                "windows",
            ),
            (r"C:\Windows\system32\svchost.exe", "0x80070020", "shutdown"),
        ];
        for (process, code, reason) in cases {
            assert_eq!(
                told(&[asked(process, code)]),
                Some(json!({ "reason": reason })),
                "{process}"
            );
        }
        let told = told(&[asked(r"C:\Users\fulano\Meu Programa.exe", "0x800000ff")]).unwrap();
        assert_eq!(
            told,
            json!({"reason": "program", "program": "Meu Programa.exe"})
        );
        assert!(!told.to_string().contains("fulano"));
    }

    #[test]
    fn o_que_e_de_outra_partida_nao_conta() {
        // Caiu às 17:22, ligou, e desta vez desligaram direito.
        let before = [
            event(6006, "2027-01-01T20:25", ""),
            event(12, "2027-01-01T20:22", ""),
            event(41, "2027-01-01T20:22", "<Data Name='BugcheckCode'>0</Data>"),
            asked(r"C:\Windows\explorer.exe", "0x0"),
        ];
        assert_eq!(told(&before), Some(json!({"reason": "shutdown"})));
        assert_eq!(told(&[]), None);
        // O registro não tem esta partida.
        let boot = epoch("2027-01-01T20:26:00").unwrap();
        assert_eq!(why(&before.concat(), boot + 3_600), None);
        assert_eq!(why("", boot), None);
        assert_eq!(why("<Event <EventID", boot), None);
    }

    struct Fake {
        up: Mutex<u64>,
        answers: Mutex<Vec<Option<String>>>,
    }

    impl BootLog for Fake {
        fn up(&self) -> Duration {
            Duration::from_secs(*self.up.lock().unwrap())
        }
        fn events(&self, within: Duration) -> Option<String> {
            assert!(within > BEFORE);
            self.answers.lock().unwrap().pop().expect("leu demais")
        }
    }

    struct Pc(Arc<Fake>, Boots, Instant);

    impl Pc {
        /// As respostas saem da última para a primeira.
        fn new(answers: Vec<Option<String>>) -> Self {
            let log = Arc::new(Fake {
                up: Mutex::new(0),
                answers: Mutex::new(answers),
            });
            Self(log.clone(), Boots::new(log), Instant::now())
        }
        fn at(&mut self, up: u64, due: bool) -> Option<serde_json::Value> {
            *self.0.up.lock().unwrap() = up;
            let now = self.2 + Duration::from_secs(up);
            let time = (epoch("2027-01-01T20:26:00").unwrap() + up as i64) * 1_000;
            self.1.turn(now, time);
            // A linha acaba depressa aqui, e a volta seguinte colhe.
            for _ in 0..200 {
                if self.1.reading.is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
                self.1.turn(now, time);
            }
            let report = self.1.report(due).map(|r| json!(r));
            self.1.heard();
            report
        }
    }

    #[test]
    fn le_uma_vez_depois_de_assentar_e_conta_uma_vez() {
        let good = format!("{}{}", event(12, BOOT, ""), fall("0", "0"));
        let mut pc = Pc::new(vec![Some(good)]);
        assert_eq!(pc.at(30, true), Some(json!({"up": 30})));
        assert_eq!(pc.at(40, false), None);
        assert_eq!(
            pc.at(95, false),
            Some(json!({"up": 95, "reason": "sudden"}))
        );
        assert_eq!(pc.at(105, false), None);
        // Com o retrato vai de novo, e sem ler outra vez.
        assert_eq!(
            pc.at(600, true),
            Some(json!({"up": 600, "reason": "sudden"}))
        );
    }

    #[test]
    fn registro_que_nao_abre_e_tentado_tres_vezes() {
        let mut pc = Pc::new(vec![None, Some(String::new()), None]);
        assert_eq!(pc.at(95, false), None);
        assert_eq!(pc.at(100, false), None);
        assert_eq!(pc.at(160, false), None);
        assert_eq!(
            pc.at(225, false),
            Some(json!({"up": 225, "reason": "unknown"}))
        );
        assert_eq!(pc.at(900, false), None);
    }

    #[test]
    fn a_pergunta_ao_registro_cabe_num_comando() {
        let text = query(Duration::from_secs(1));
        assert!(text.contains("EventID=41)") && text.contains("<= 1000]"));
        assert_eq!(
            text.matches(['(', '[']).count(),
            text.matches([')', ']']).count()
        );
    }
}
