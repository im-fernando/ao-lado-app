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
/// O passado que se conta uma vez, quando a API pede. A folga é para achar quem desligou antes.
const PAST: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Passando disto, a mais velha é que fica de fora.
const MOST: usize = 300;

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

/// Uma vez que ligou, e por que tinha desligado.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Start {
    at: i64,
    /// Quanto ficou fora, em segundos.
    away: Option<i64>,
    why: Why,
}

/// Contado para trás: a hora do posto pode estar errada, e a distância até agora não muda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Past {
    ago: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    away: Option<i64>,
    #[serde(flatten)]
    why: Why,
}

pub(crate) struct Event<'a> {
    pub(crate) id: u32,
    /// 1 é crítico, 2 é erro, 3 é aviso. Zero: não diz.
    pub(crate) level: u32,
    pub(crate) at: i64,
    /// Só na queda: a última hora em que o Windows estava de pé.
    stopped: Option<i64>,
    data: Vec<(&'a str, &'a str)>,
}

impl Event<'_> {
    /// O dado pela ordem: nos registros antigos eles não têm nome.
    pub(crate) fn text(&self, at: usize) -> &str {
        self.data.get(at).map_or("", |(_, value)| *value)
    }

    pub(crate) fn named(&self, name: &str) -> Option<&str> {
        self.data
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
    }

    /// Preenchido, e diferente de zero.
    fn has(&self, name: &str) -> bool {
        self.data.iter().any(|(key, value)| {
            let digits = value.trim_start_matches("0x");
            *key == name && !digits.trim_matches('0').is_empty()
        })
    }
}

pub(crate) fn events(xml: &str) -> Vec<Event<'_>> {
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
                level: between(event, "<Level>", "</Level>")
                    .and_then(|level| level.trim().parse().ok())
                    .unwrap_or(0),
                at,
                stopped: between(event, "<Binary>", "</Binary>").and_then(stopped),
                data,
            })
        })
        .collect()
}

/// O 6008 traz a hora da queda duas vezes em binário, na de lá e na de Greenwich. O texto dele muda com
/// o idioma do Windows.
fn stopped(hex: &str) -> Option<i64> {
    let word = |at: usize| {
        let low = u8::from_str_radix(hex.get(at * 4..at * 4 + 2)?, 16).ok()?;
        let high = u8::from_str_radix(hex.get(at * 4 + 2..at * 4 + 4)?, 16).ok()?;
        Some(u16::from_le_bytes([low, high]))
    };
    // Ano, mês, dia da semana, dia, hora, minuto, segundo e milésimo.
    let time = |from: usize| {
        let (year, month, day) = (word(from)?, word(from + 1)?, word(from + 3)?);
        let (hour, minute, second) = (word(from + 4)?, word(from + 5)?, word(from + 6)?);
        epoch(&format!(
            "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}"
        ))
    };
    let (there, utc) = (time(0)?, time(8)?);
    // Nenhum fuso passa de 14 horas, e todos andam de quarto em quarto: fora disto, não é a hora.
    let zone = there - utc;
    (zone.abs() <= 14 * 3_600 && zone % 900 == 0).then_some(utc)
}

/// `boot`: quando ligou, em segundos desde 1970. `None`: o registro não diz.
pub fn why(xml: &str, boot: i64) -> Option<Why> {
    let events = events(xml);
    let boots = || events.iter().filter(|e| e.id == 12).map(|e| e.at);
    let start = boots()
        .filter(|at| (at - boot).abs() <= NEAR)
        .min_by_key(|at| (at - boot).abs())?;
    let previous = boots().filter(|at| *at < start).max().unwrap_or(i64::MIN);
    explain(&events, previous, start, i64::MAX)
}

/// Todas as vezes que ligou, da mais velha para a mais nova. Dormir e acordar não aparece: o Windows
/// não liga de novo.
fn starts(xml: &str) -> Vec<Start> {
    let events = events(xml);
    let mut boots: Vec<_> = events.iter().filter(|e| e.id == 12).map(|e| e.at).collect();
    boots.sort_unstable();
    boots.dedup();
    boots
        .iter()
        .enumerate()
        .map(|(i, at)| {
            let previous = if i > 0 { boots[i - 1] } else { i64::MIN };
            let next = boots.get(i + 1).copied().unwrap_or(i64::MAX);
            let fell = events
                .iter()
                .filter(|e| is_after(e, *at, next))
                .find_map(|e| e.stopped);
            let left = events
                .iter()
                .filter(|e| e.id == 6006 && e.at > previous && e.at <= *at)
                .map(|e| e.at)
                .max();
            Start {
                at: *at,
                away: fell
                    .or(left)
                    .filter(|stop| *stop > previous && stop <= at)
                    .map(|stop| at - stop),
                why: explain(&events, previous, *at, next).unwrap_or(Reason::Unknown.into()),
            }
        })
        .collect()
}

/// O Windows só descobre que caiu quando liga de novo. A folga é a da ordem entre os dois registros.
fn is_after(event: &Event, start: i64, next: i64) -> bool {
    event.at >= start - 2 && event.at < next.saturating_sub(2)
}

fn explain(events: &[Event], previous: i64, start: i64, next: i64) -> Option<Why> {
    let after = |id: u32| {
        events
            .iter()
            .find(|e| e.id == id && is_after(e, start, next))
    };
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
    let text = |at: usize| asked.text(at);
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
    /// Lendo o passado. Dentro, nada quer dizer que o registro não abriu.
    digging: Option<Receiver<Option<Vec<Start>>>>,
    digs: u32,
    dug: Option<Instant>,
    past: Option<Vec<Start>>,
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
            digging: None,
            digs: 0,
            dug: None,
            past: None,
        }
    }

    /// A API ainda não tem o que houve antes de o Ao Lado contar. Ela pede até receber.
    pub fn remember(&mut self, now: Instant) {
        let waiting = self
            .dug
            .is_some_and(|at| now.saturating_duration_since(at) < AGAIN);
        if self.digging.is_some() || self.past.is_some() || waiting || self.log.up() < SETTLED {
            return;
        }
        self.dug = Some(now);
        self.digs += 1;
        let (send, digging) = channel();
        let log = self.log.clone();
        std::thread::Builder::new()
            .name("partidas".to_owned())
            .spawn(move || {
                send.send(log.events(PAST + BEFORE).map(|xml| starts(&xml)))
                    .ok()
            })
            .ok();
        self.digging = Some(digging);
    }

    fn collect(&mut self) {
        let Some(digging) = &self.digging else {
            return;
        };
        let found = match digging.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
            Ok(found) => found,
        };
        self.digging = None;
        // Não abre de jeito nenhum: responde vazio, para a API parar de pedir.
        self.past = found.or_else(|| (self.digs >= TRIES).then(Vec::new));
    }

    /// Vai em toda volta, até a API responder. `time`: a hora daqui, em milissegundos.
    pub fn past(&self, time: i64) -> Option<Vec<Past>> {
        let now = time / 1_000;
        let recent = |start: &&Start| (0..=PAST.as_secs() as i64).contains(&(now - start.at));
        let told = self.past.as_ref()?.iter().rev().filter(recent).take(MOST);
        Some(
            told.map(|start| Past {
                ago: now - start.at,
                away: start.away,
                why: start.why.clone(),
            })
            .collect(),
        )
    }

    /// Chame a cada volta. `time`: a hora daqui, em milissegundos.
    pub fn turn(&mut self, now: Instant, time: i64) {
        self.collect();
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
        self.past = None;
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

    /// A hora da queda como o Windows a grava: a de lá, a de Greenwich, e números que não interessam.
    fn binary(day: u16, hour: u16, minute: u16) -> String {
        let time = |hour| [2027, 1, 4, day, hour, minute, 0, 0];
        let words = time(hour - 3).into_iter().chain(time(hour)).chain([60, 0]);
        let hex: String = words
            .flat_map(u16::to_le_bytes)
            .fold(String::new(), |hex, byte| format!("{hex}{byte:02X}"));
        format!("<Data>17:20:31</Data><Binary>{hex}</Binary>")
    }

    #[test]
    fn a_hora_da_queda_vem_em_binario() {
        // De um Windows de verdade, publicado num fórum: 21/07/2011, 05:47:37 lá, 08:47:37 em Greenwich.
        let real =
            "DB0707000400150005002F0025001602DB0707000400150008002F0025001602600900003C000000";
        assert_eq!(stopped(real), epoch("2011-07-21T08:47:37"));
        assert_eq!(stopped("DB07"), None);
        assert_eq!(stopped("não é número"), None);
        assert_eq!(stopped(&"FF".repeat(40)), None);
    }

    #[test]
    fn conta_o_passado_cada_queda_na_sua_vez() {
        let on = |time: &str| event(12, time, "");
        let fell = |time: &str| event(41, time, "<Data Name='BugcheckCode'>0</Data>");
        // Da mais nova para a mais velha, como o Windows entrega.
        let xml = [
            fell("2027-01-03T20:26"),
            event(6008, "2027-01-03T20:26", &binary(3, 19, 51)),
            on("2027-01-03T20:26"),
            on("2027-01-02T10:00"),
            event(6006, "2027-01-02T09:58", ""),
            fell("2027-01-01T20:26"),
            on("2027-01-01T20:26"),
            // Dormiu e acordou: nenhuma partida entre estas.
        ]
        .concat();
        let told: Vec<_> = starts(&xml)
            .iter()
            .map(|s| (s.why.reason, s.away))
            .collect();
        assert_eq!(
            told,
            [
                (Reason::Sudden, None),
                (Reason::Shutdown, Some(120)),
                (Reason::Sudden, Some(35 * 60 + 1)),
            ]
        );
        assert!(starts("").is_empty());
    }

    #[test]
    fn o_passado_vai_ate_a_api_ouvir_e_so_quando_ela_pede() {
        let log = Arc::new(Fake {
            up: Mutex::new(600),
            answers: Mutex::new(vec![Some(event(12, BOOT, "")), None]),
        });
        let mut boots = Boots::new(log);
        // O motivo desta partida já foi lido.
        boots.why = Some(Reason::Unknown.into());
        let start = Instant::now();
        let time = (epoch("2027-01-01T20:26:01").unwrap() + 600) * 1_000;
        let turn = |boots: &mut Boots, after: u64| {
            let now = start + Duration::from_secs(after);
            for _ in 0..200 {
                boots.turn(now, time);
                if boots.digging.is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            boots.past(time).map(|p| json!(p))
        };
        assert_eq!(turn(&mut boots, 0), None);
        boots.remember(start);
        assert_eq!(turn(&mut boots, 1), None, "não abriu");
        boots.remember(start + Duration::from_secs(10));
        assert!(boots.digging.is_none(), "espera para tentar de novo");
        boots.remember(start + Duration::from_secs(61));
        let told = Some(json!([{"ago": 600, "reason": "unknown"}]));
        assert_eq!(turn(&mut boots, 62), told);
        assert_eq!(turn(&mut boots, 70), told);
        boots.heard();
        assert_eq!(turn(&mut boots, 80), None);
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
