//! O que há com a rede deste computador quando não se entra nele, ou quando ele some.
//!
//! Só olha. Com a API respondendo, vê se outro aparelho usa o mesmo IP e se as portas do acesso passam.
//! Sem ela, procura a causa aqui, e conta quando a rede voltar: antes não há por onde contar.

use serde::Serialize;
use std::{
    net::Ipv4Addr,
    sync::{
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

const EVERY: Duration = Duration::from_secs(5 * 60);
/// Sem a API, a causa pode passar antes da próxima olhada.
const LOST_EVERY: Duration = Duration::from_secs(60);
/// O conflito de ontem já passou, ou aconteceu de novo.
const REMEMBER: Duration = Duration::from_secs(24 * 60 * 60);
/// O registro do Windows demora a gravar, e as olhadas não são pontuais.
const OVERLAP: Duration = Duration::from_secs(2 * 60);
/// Menos que isto é tropeço, e a olhada pode nem ter terminado.
const SHORT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub ip: Ipv4Addr,
    /// O Windows deixou de usar, porque outro aparelho já usa.
    pub duplicate: bool,
    /// Quem deu foi o roteador.
    pub automatic: bool,
}

/// Uma placa de rede ligada.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Card {
    pub addresses: Vec<Address>,
    pub gateway: Option<Ipv4Addr>,
}

/// Outro aparelho com o mesmo IP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    pub address: Ipv4Addr,
    /// O número da placa do outro aparelho.
    pub device: Option<String>,
    pub ago: Duration,
}

/// O sistema por baixo. Nada aqui muda a rede.
pub trait Wire: Send + Sync {
    /// `None`: não deu para saber.
    fn cards(&self) -> Option<Vec<Card>>;
    fn clashes(&self, within: Duration) -> Vec<Clash>;
    fn gateway_answers(&self, gateway: Ipv4Addr) -> bool;
    /// Um site que não é nosso: `None`, nem o nome dele se acha.
    fn web(&self) -> Option<bool>;
    /// A porta em que o servidor de conexão chama este computador.
    fn reaches_calls(&self) -> bool;
    /// A porta por onde passa a tela.
    fn reaches_screen(&self) -> bool;
    /// O servidor de conexão responde a este computador. `None`: ainda não se sabe.
    fn registered(&self) -> Option<bool>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cause {
    Clash,
    /// Nenhuma placa ligada a nada.
    Unplugged,
    /// Ligada, e o roteador não deu endereço.
    NoAddress,
    Gateway,
    Internet,
    /// A internet passa, e os nomes dos sites não se acham.
    Names,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Access {
    calls: bool,
    screen: bool,
    registered: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ClashReport {
    address: String,
    device: Option<String>,
    /// Há quantos segundos. Em segundos, e não em hora: o relógio do posto pode estar errado.
    ago: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct OutageReport {
    cause: Cause,
    /// Há quantos segundos a rede voltou.
    ago: u64,
    lasted: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    address: Option<String>,
    /// Quem deu o IP foi o roteador. Nulo: não se sabe.
    automatic: Option<bool>,
    clash: Option<ClashReport>,
    access: Option<Access>,
    outage: Option<OutageReport>,
}

struct Seen {
    ours: Vec<Address>,
    /// Por onde este computador sai.
    main: Option<Address>,
    clash: Option<Clash>,
    access: Option<Access>,
    cause: Option<Cause>,
}

/// `lost`: a API não responde, e se procura a causa. Com ela respondendo, só se veem as portas.
fn look(wire: &dyn Wire, within: Duration, lost: bool) -> Seen {
    let cards = wire.cards();
    let known = cards.is_some();
    let cards = cards.unwrap_or_default();
    let ours: Vec<Address> = cards.iter().flat_map(|c| c.addresses.clone()).collect();
    let usable = |a: &&Address| !a.duplicate && !a.ip.is_link_local();
    let way_out = cards
        .iter()
        .find(|c| c.gateway.is_some() && c.addresses.iter().any(|a| usable(&a)));
    let main = way_out
        .and_then(|c| c.addresses.iter().find(usable))
        .cloned();

    let mut clashes = wire.clashes(within);
    // Depois de trocar de IP, o conflito antigo é passado. Sem rede, ele pode ser a causa.
    clashes.retain(|c| lost || ours.iter().any(|a| a.ip == c.address));
    clashes.sort_by_key(|c| c.ago);
    let mut clash = clashes.into_iter().next();
    if let Some(taken) = ours.iter().find(|a| a.duplicate) {
        let device = clash
            .take()
            .filter(|c| c.address == taken.ip)
            .and_then(|c| c.device);
        clash = Some(Clash {
            address: taken.ip,
            device,
            ago: Duration::ZERO,
        });
    }

    let access = (!lost).then(|| Access {
        calls: wire.reaches_calls(),
        screen: wire.reaches_screen(),
        registered: wire.registered(),
    });
    let cause = lost.then(|| {
        if clash.is_some() {
            return Some(Cause::Clash);
        }
        if known && ours.is_empty() {
            return Some(Cause::Unplugged);
        }
        if known && !ours.iter().any(|a| usable(&a)) {
            return Some(Cause::NoAddress);
        }
        match wire.web() {
            // A rede está boa: quem não respondeu foi o nosso servidor.
            Some(true) => None,
            other => {
                let gateway = way_out.and_then(|c| c.gateway);
                if gateway.is_some_and(|g| !wire.gateway_answers(g)) {
                    Some(Cause::Gateway)
                } else if other.is_none() && (wire.reaches_calls() || wire.reaches_screen()) {
                    Some(Cause::Names)
                } else {
                    Some(Cause::Internet)
                }
            }
        }
    });
    Seen {
        ours,
        main,
        clash,
        access,
        cause: cause.flatten(),
    }
}

struct Silence {
    since: Instant,
    cause: Option<Cause>,
}

struct Outage {
    cause: Cause,
    ended: Instant,
    lasted: Duration,
}

struct Looking {
    started: Instant,
    lost: bool,
    answer: Receiver<Seen>,
}

pub struct Inspector {
    wire: Arc<dyn Wire>,
    looking: Option<Looking>,
    last: Option<Instant>,
    seen: Option<Seen>,
    clash: Option<(Clash, Instant)>,
    silence: Option<Silence>,
    outage: Option<Outage>,
    /// Há novidade que a API ainda não ouviu.
    news: bool,
}

impl Inspector {
    pub fn new(wire: Arc<dyn Wire>) -> Self {
        Self {
            wire,
            looking: None,
            last: None,
            seen: None,
            clash: None,
            silence: None,
            outage: None,
            news: false,
        }
    }

    /// Chame a cada volta. A olhada anda numa linha própria: porta fechada demora a dizer que não.
    pub fn turn(&mut self, now: Instant) {
        self.collect();
        let every = if self.silence.is_some() {
            LOST_EVERY
        } else {
            EVERY
        };
        if self
            .last
            .map_or(true, |at| now.saturating_duration_since(at) >= every)
        {
            self.start(now);
        }
    }

    fn start(&mut self, now: Instant) {
        if self.looking.is_some() {
            return;
        }
        let lost = self.silence.is_some();
        let within = match (&self.silence, self.last) {
            (Some(silence), _) => now.saturating_duration_since(silence.since) + OVERLAP,
            (None, Some(last)) => now.saturating_duration_since(last) + OVERLAP,
            (None, None) => REMEMBER,
        };
        self.last = Some(now);
        let (send, answer) = channel();
        let wire = self.wire.clone();
        let started = std::thread::Builder::new()
            .name("rede".to_owned())
            .spawn(move || {
                send.send(look(wire.as_ref(), within, lost)).ok();
            });
        if started.is_ok() {
            self.looking = Some(Looking {
                started: now,
                lost,
                answer,
            });
        }
    }

    fn collect(&mut self) {
        let Some(looking) = &self.looking else {
            return;
        };
        let seen = match looking.answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.looking = None;
                return;
            }
            Ok(seen) => seen,
        };
        let (at, lost) = (looking.started, looking.lost);
        self.looking = None;
        if let Some(clash) = seen.clash.clone() {
            self.clash = Some((clash, at));
        } else if !lost {
            let ours = |ip| seen.ours.iter().any(|a| a.ip == ip);
            self.clash = self.clash.take().filter(|(clash, _)| ours(clash.address));
        }
        if let Some(silence) = self.silence.as_mut().filter(|_| lost) {
            // A última que se achou: no começo a placa pode só estar acordando.
            silence.cause = seen.cause.or(silence.cause);
        }
        // Sem a API não se viram as portas, e o que se sabia delas pode ter mudado.
        if !lost {
            self.seen = Some(seen);
            self.news = true;
        }
    }

    /// O que contar nesta volta. Nada de novo, nada a contar.
    pub fn report(&self, now: Instant) -> Option<Report> {
        let seen = self.seen.as_ref().filter(|_| self.news)?;
        let since = |at: Instant| now.saturating_duration_since(at);
        Some(Report {
            address: seen.main.as_ref().map(|a| a.ip.to_string()),
            automatic: seen.main.as_ref().map(|a| a.automatic),
            clash: self.clash.as_ref().and_then(|(clash, at)| {
                let ago = clash.ago + since(*at);
                (ago < REMEMBER).then(|| ClashReport {
                    address: clash.address.to_string(),
                    device: clash.device.clone(),
                    ago: ago.as_secs(),
                })
            }),
            access: seen.access,
            outage: self.outage.as_ref().map(|o| OutageReport {
                cause: o.cause,
                ago: since(o.ended).as_secs(),
                lasted: o.lasted.as_secs(),
            }),
        })
    }

    /// A API respondeu à volta em que isto foi.
    pub fn heard(&mut self, now: Instant) {
        if self.news {
            self.news = false;
            self.outage = None;
        }
        let Some(silence) = self.silence.take() else {
            return;
        };
        let lasted = now.saturating_duration_since(silence.since);
        if let Some(cause) = silence.cause.filter(|_| lasted >= SHORT) {
            self.outage = Some(Outage {
                cause,
                ended: now,
                lasted,
            });
        }
        // Com a rede de volta, olha de novo antes de contar.
        if self.outage.is_some() {
            self.last = None;
        }
    }

    pub fn unheard(&mut self, now: Instant) {
        if self.silence.is_none() {
            self.silence = Some(Silence {
                since: now,
                cause: None,
            });
            self.start(now);
        }
    }
}

/// O que o Windows anotou de endereço repetido, em XML. O texto do aviso muda com o idioma; os
/// campos, não.
pub fn clashes_from_log(xml: &str, now: i64) -> Vec<Clash> {
    xml.split("<Event ")
        .skip(1)
        .filter_map(|event| {
            let at = between(event, "SystemTime='", "'")
                .or_else(|| between(event, "SystemTime=\"", "\""))
                .and_then(epoch)?;
            let fields: Vec<&str> = event
                .split("<Data>")
                .skip(1)
                .filter_map(|rest| rest.split("</Data>").next())
                .map(str::trim)
                .collect();
            Some(Clash {
                address: fields.iter().find_map(|f| f.parse().ok())?,
                device: fields.iter().find_map(|f| device(f)),
                // O relógio pode ter sido acertado depois.
                ago: Duration::from_secs(u64::try_from(now - at).unwrap_or(0)),
            })
        })
        .collect()
}

pub(crate) fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    text.split_once(start)?.1.split(end).next()
}

fn device(text: &str) -> Option<String> {
    let pairs: Vec<&str> = text.split(['-', ':']).collect();
    let fine = pairs.len() == 6
        && pairs
            .iter()
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()));
    fine.then(|| pairs.join("-").to_uppercase())
}

/// `2027-01-01T22:19:04.1234567Z` em segundos desde 1970.
pub(crate) fn epoch(text: &str) -> Option<i64> {
    let part = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let seconds = part(11, 13)? * 3_600 + part(14, 16)? * 60 + part(17, 19)?;
    // Conta o ano a partir de março, e o dia a mais do bissexto cai no fim.
    let shifted = (month + 9) % 12;
    let year = year - i64::from(month <= 2);
    let days = year * 365 + year.div_euclid(4) - year.div_euclid(100)
        + year.div_euclid(400)
        + (shifted * 306 + 5) / 10
        + day
        - 1
        - 719_468;
    Some(days * 86_400 + seconds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::sync::Mutex;

    const HOME: Ipv4Addr = Ipv4Addr::new(192, 168, 0, 10);
    const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 0, 1);

    #[derive(Clone)]
    struct Net {
        cards: Option<Vec<Card>>,
        clashes: Vec<Clash>,
        gateway: bool,
        web: Option<bool>,
        calls: bool,
        screen: bool,
        registered: Option<bool>,
    }

    struct Fake {
        net: Mutex<Net>,
        asked: Mutex<Vec<Duration>>,
    }

    impl Wire for Fake {
        fn cards(&self) -> Option<Vec<Card>> {
            self.net.lock().unwrap().cards.clone()
        }
        fn clashes(&self, within: Duration) -> Vec<Clash> {
            self.asked.lock().unwrap().push(within);
            let mut list = self.net.lock().unwrap().clashes.clone();
            list.retain(|c| c.ago <= within);
            list
        }
        fn gateway_answers(&self, _: Ipv4Addr) -> bool {
            self.net.lock().unwrap().gateway
        }
        fn web(&self) -> Option<bool> {
            self.net.lock().unwrap().web
        }
        fn reaches_calls(&self) -> bool {
            self.net.lock().unwrap().calls
        }
        fn reaches_screen(&self) -> bool {
            self.net.lock().unwrap().screen
        }
        fn registered(&self) -> Option<bool> {
            self.net.lock().unwrap().registered
        }
    }

    fn card(ip: Ipv4Addr) -> Card {
        Card {
            addresses: vec![Address {
                ip,
                duplicate: false,
                automatic: true,
            }],
            gateway: Some(ROUTER),
        }
    }

    fn good() -> Net {
        Net {
            cards: Some(vec![card(HOME)]),
            clashes: vec![],
            gateway: true,
            web: Some(true),
            calls: true,
            screen: true,
            registered: Some(true),
        }
    }

    fn clash(address: Ipv4Addr, ago: u64) -> Clash {
        Clash {
            address,
            device: Some("00-11-22-33-44-55".to_owned()),
            ago: Duration::from_secs(ago),
        }
    }

    struct Pc(Arc<Fake>, Inspector, Instant);

    impl Pc {
        fn new(net: Net) -> Self {
            let wire = Arc::new(Fake {
                net: Mutex::new(net),
                asked: Mutex::default(),
            });
            Self(wire.clone(), Inspector::new(wire), Instant::now())
        }
        fn change(&self, change: impl Fn(&mut Net)) {
            change(&mut self.0.net.lock().unwrap());
        }
        fn settle(&mut self) {
            while self.1.looking.is_some() {
                self.1.collect();
                std::thread::yield_now();
            }
        }
        /// Uma volta aos tantos segundos: o que foi contado, se a API respondeu.
        fn go(&mut self, second: u64, api: bool) -> Option<Value> {
            let now = self.2 + Duration::from_secs(second);
            self.1.turn(now);
            self.settle();
            let report = self.1.report(now).map(|r| json!(r));
            if api {
                self.1.heard(now);
                report
            } else {
                self.1.unheard(now);
                self.settle();
                None
            }
        }
    }

    #[test]
    fn rede_boa_conta_uma_vez_por_olhada() {
        let mut pc = Pc::new(good());
        assert_eq!(
            pc.go(0, true),
            Some(json!({
                "address": "192.168.0.10",
                "automatic": true,
                "clash": null,
                "access": { "calls": true, "screen": true, "registered": true },
                "outage": null,
            }))
        );
        for second in (10..300).step_by(10) {
            assert_eq!(pc.go(second, true), None, "{second}");
        }
        assert!(pc.go(300, true).is_some());
        // O passado inteiro só na primeira vez.
        assert_eq!(*pc.0.asked.lock().unwrap(), [REMEMBER, EVERY + OVERLAP]);
    }

    #[test]
    fn o_conflito_envelhece_e_some_quando_o_ip_muda() {
        let mut pc = Pc::new(good());
        pc.change(|n| n.clashes = vec![clash(HOME, 600), clash(HOME, 60)]);
        assert_eq!(
            pc.go(0, true).unwrap()["clash"],
            json!({ "address": "192.168.0.10", "device": "00-11-22-33-44-55", "ago": 60 })
        );
        pc.change(|n| n.clashes = vec![]);
        assert_eq!(pc.go(300, true).unwrap()["clash"]["ago"], 360);
        pc.change(|n| n.cards = Some(vec![card(Ipv4Addr::new(192, 168, 0, 77))]));
        assert!(pc.go(600, true).unwrap()["clash"].is_null());
    }

    #[test]
    fn o_conflito_de_um_ip_que_nao_e_mais_daqui_nao_conta() {
        let mut pc = Pc::new(good());
        pc.change(|n| n.clashes = vec![clash(Ipv4Addr::new(192, 168, 0, 99), 60)]);
        assert!(pc.go(0, true).unwrap()["clash"].is_null());
    }

    #[test]
    fn o_ip_que_o_windows_largou_e_conflito_agora() {
        let mut pc = Pc::new(good());
        pc.change(|n| {
            let mut taken = card(HOME);
            taken.addresses[0].duplicate = true;
            n.cards = Some(vec![taken, card(Ipv4Addr::new(10, 0, 0, 5))]);
        });
        let told = pc.go(0, true).unwrap();
        assert_eq!(told["clash"]["ago"], 0);
        assert_eq!(told["address"], "10.0.0.5");
    }

    #[test]
    fn a_causa_da_queda_vai_quando_a_rede_volta() {
        type Break = fn(&mut Net);
        let cases: [(&str, Break); 7] = [
            ("clash", |n| n.clashes = vec![clash(HOME, 5)]),
            ("unplugged", |n| n.cards = Some(vec![])),
            ("no-address", |n| {
                n.cards = Some(vec![Card {
                    gateway: None,
                    ..card(Ipv4Addr::new(169, 254, 3, 4))
                }]);
            }),
            ("gateway", |n| (n.web, n.gateway) = (None, false)),
            ("internet", |n| {
                (n.web, n.calls, n.screen) = (None, false, false);
            }),
            ("internet", |n| n.web = Some(false)),
            ("names", |n| n.web = None),
        ];
        for (cause, breaks) in cases {
            let mut pc = Pc::new(good());
            pc.go(0, true);
            pc.change(breaks);
            for second in [10, 40, 70, 100, 130] {
                pc.go(second, false);
            }
            pc.change(|n| *n = good());
            pc.go(160, true);
            let told = pc.go(170, true).unwrap();
            assert_eq!(
                told["outage"],
                json!({ "cause": cause, "ago": 10, "lasted": 150 }),
                "{cause}"
            );
            // Uma vez só.
            assert!(pc.go(480, true).unwrap()["outage"].is_null(), "{cause}");
        }
    }

    #[test]
    fn o_nosso_servidor_fora_ou_um_tropeco_nao_e_culpa_da_rede() {
        let mut pc = Pc::new(good());
        pc.go(0, true);
        for second in [10, 40, 70, 100] {
            pc.go(second, false);
        }
        pc.go(130, true);
        assert_eq!(pc.go(140, true), None);

        pc.change(|n| n.web = None);
        pc.go(150, false);
        pc.change(|n| *n = good());
        pc.go(180, true);
        assert_eq!(pc.go(190, true), None);
    }

    #[test]
    fn porta_fechada_aparece_e_o_que_nao_se_ouviu_vai_de_novo() {
        let mut pc = Pc::new(good());
        pc.change(|n| (n.screen, n.registered) = (false, None));
        assert_eq!(pc.go(0, false), None);
        pc.go(30, true);
        let told = pc.go(330, true).unwrap();
        assert_eq!(
            told["access"],
            json!({ "calls": true, "screen": false, "registered": null })
        );
    }

    #[test]
    fn le_o_registro_do_windows() {
        let event = |time: &str, ip: &str| {
            format!(
                "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System>\
                <Provider Name='Tcpip'/><EventID Qualifiers='49152'>4199</EventID>\
                <TimeCreated SystemTime='{time}'/><Computer>POSTO</Computer></System><EventData>\
                <Data></Data><Data>{ip}</Data><Data>00-1a-22-33-44-55</Data>\
                <Binary>00000000</Binary></EventData></Event>"
            )
        };
        let xml = event("2027-01-01T22:19:04.123456700Z", "192.168.0.10")
            + &event("torta", "192.168.0.11")
            + &event("2027-01-01T22:30:00.000Z", "sem ip");
        // 2027-01-01T22:20:04Z
        assert_eq!(
            clashes_from_log(&xml, 1_798_842_004),
            [Clash {
                address: HOME,
                device: Some("00-1A-22-33-44-55".to_owned()),
                ago: Duration::from_secs(60),
            }]
        );
        // O relógio foi atrasado depois do registro.
        assert_eq!(clashes_from_log(&xml, 0)[0].ago, Duration::ZERO);
        assert!(clashes_from_log("", 0).is_empty());
        assert_eq!(epoch("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch("2028-02-29T12:00:00Z"), Some(1_835_438_400));
    }
}
