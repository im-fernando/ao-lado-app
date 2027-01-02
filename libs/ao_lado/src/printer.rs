//! "Não está imprimindo?": o que o Windows sabe da impressora, e o que dá para consertar daqui.
//!
//! O caso mais comum é o cabo que mudou de entrada: cada entrada USB ganha um número (`USB001`), e
//! a fila continua mandando para o antigo. O número certo está anotado no próprio Windows, então não
//! é preciso testar um por um.

use crate::tune::starter_id;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

/// O que o Windows respondeu, sem interpretar.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub spooler: String,
    pub queues: Vec<Queue>,
    pub devices: Vec<Device>,
    /// Toda entrada que já teve impressora, com ela ligada ou não.
    pub ports: Vec<Port>,
    /// A versão do Windows: compilação e revisão.
    pub build: u32,
    pub ubr: u32,
    /// Os drivers de impressora já instalados.
    pub drivers: Vec<String>,
    /// As portas de rede, com o endereço de cada uma.
    pub nets: Vec<Net>,
    /// Quem está usando o computador. Com duas pessoas dentro, ninguém.
    pub user: Option<User>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Net {
    pub port: String,
    pub host: String,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct User {
    pub sid: String,
    /// `LegacyDefaultPrinterMode`: 1 é "não troque a padrão sozinho". Sem valor, -1.
    pub legacy: i64,
    /// A impressora padrão dela.
    pub printer: String,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Queue {
    pub name: String,
    pub port: String,
    pub driver: String,
    pub version: String,
    pub offline: bool,
    pub state: u32,
    /// O papel de agora, e os que o driver oferece.
    pub paper: String,
    pub papers: Vec<String>,
    pub jobs: Vec<RawJob>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct RawJob {
    pub id: u32,
    pub mask: u32,
    pub minutes: i64,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub service: String,
    pub problem: u32,
    /// O Windows pode desligar para economizar. Nem todo aparelho diz.
    pub sleeps: Option<bool>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Port {
    pub port: String,
    pub device: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Aim {
    /// A fila manda para onde há impressora.
    Live,
    /// A impressora está em outra entrada, e só pode ser esta.
    Moved { to: String },
    /// Há impressora em outra entrada, e não dá para saber se é esta.
    Choose,
    /// Nenhuma impressora USB ligada neste computador.
    Gone,
    /// Não é USB: rede ou porta COM. Daqui não se mexe.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Job {
    pub id: u32,
    pub minutes: i64,
    /// Não vai sair sozinha.
    pub stuck: bool,
}

#[derive(Debug, Serialize)]
pub struct Printer {
    pub id: String,
    pub name: String,
    pub port: String,
    pub driver: String,
    pub version: String,
    pub aim: Aim,
    /// A entrada de antes do nosso conserto: dá para voltar.
    pub before: Option<String>,
    pub offline: bool,
    pub paused: bool,
    /// O que a própria impressora reclama, quando conta.
    pub complaint: Option<&'static str>,
    pub jobs: Vec<Job>,
    /// O nome da original, quando o Windows criou esta ao mudar o cabo de entrada.
    pub copy_of: Option<String>,
    /// Papel de escritório numa impressora que tem bobina: cupom comprido sai pela metade.
    pub short_paper: Option<ShortPaper>,
    pub net: Option<NetLook>,
    /// Foi criada por nós, e dá para desfazer.
    pub created: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ShortPaper {
    pub now: String,
    pub roll: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct NetLook {
    pub host: String,
    pub answers: bool,
}

/// Estava aqui e sumiu do Windows.
#[derive(Debug, Serialize)]
pub struct Missing {
    pub id: String,
    pub name: String,
    pub driver: String,
    /// Onde pôr de volta. Sem isto, falta ligar a impressora, ou há mais de uma.
    pub to: Option<String>,
    pub has_driver: bool,
}

/// O aparelho que o Windows pode desligar sozinho.
#[derive(Debug, Serialize)]
pub struct Nap {
    pub id: String,
    pub name: String,
    pub sleeps: bool,
    /// Fomos nós que tiramos, e dá para voltar.
    pub ours: bool,
}

#[derive(Debug, Serialize)]
pub struct DefaultPrinter {
    pub name: String,
    /// O Windows troca a padrão sozinho.
    pub wanders: bool,
    pub ours: bool,
}

/// Um aparelho com defeito no Windows.
#[derive(Debug, Serialize)]
pub struct Broken {
    pub id: String,
    pub name: String,
    pub problem: u32,
    /// Dá para religar daqui: é impressora, e o defeito é dos que passam.
    pub fixable: bool,
}

#[derive(Debug, Serialize)]
pub struct Place {
    pub port: String,
    pub device: String,
}

#[derive(Debug, Serialize)]
pub struct Look {
    pub spooler: bool,
    pub printers: Vec<Printer>,
    /// As entradas com impressora ligada agora.
    pub places: Vec<Place>,
    pub broken: Vec<Broken>,
    /// O cabo conversor que o driver da Prolific recusa.
    pub prolific: bool,
    pub missing: Vec<Missing>,
    pub naps: Vec<Nap>,
    pub default: Option<DefaultPrinter>,
    /// Uma atualização do Windows que quebrou impressora térmica, sem a correção.
    pub flawed_windows: bool,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Order {
    pub action: String,
    /// O apelido da impressora, ou do aparelho com defeito.
    pub target: String,
    pub port: String,
    pub job: u32,
    pub host: String,
    pub on: bool,
}

/// Uma coisa só, já conferida, que o Windows vai fazer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    StartSpooler,
    RestartSpooler,
    Point {
        queue: String,
        port: String,
    },
    Resume {
        queue: String,
    },
    Online {
        queue: String,
    },
    Drop {
        queue: String,
        job: u32,
    },
    Enable {
        device: String,
    },
    Restart {
        device: String,
    },
    Create {
        queue: String,
        driver: String,
        port: String,
    },
    Remove {
        queue: String,
    },
    /// `value` -1 tira a anotação.
    Legacy {
        sid: String,
        value: i64,
    },
    Power {
        device: String,
        sleeps: bool,
    },
    Address {
        queue: String,
        host: String,
    },
}

pub trait Printers {
    fn seen(&mut self) -> Option<Seen>;
    fn act(&mut self, act: &Act) -> Result<(), String>;
    /// Manda os bytes como estão, e devolve o número da impressão na fila.
    fn raw(&mut self, queue: &str, bytes: &[u8]) -> Result<u32, String>;
    /// Há uma impressora atendendo neste endereço? Um só por vez, o que a pessoa informou.
    fn answers(&self, host: &str) -> bool {
        answers(host)
    }
    /// Quanto esperar entre uma olhada e outra.
    fn breath(&self) -> Duration {
        Duration::from_secs(1)
    }
}

const PAUSED: u32 = 0x1;
const OFFLINE: u32 = 0x80;
/// Erro, sem impressora, sem papel, barrada pelo driver ou esperando alguém.
const JOB_TROUBLE: u32 = 0x2 | 0x20 | 0x40 | 0x200 | 0x400;
const JOB_LATE: i64 = 3;
const SILENT: &str = "O Windows não respondeu sobre as impressoras. Tente de novo.";
const CHANGED: &str = "Isto mudou no computador. Confira de novo.";
/// Os defeitos que passam ao religar: desativado, não iniciou e parou por falha.
const PASSING: [u32; 3] = [22, 10, 43];

fn usb_port(text: &str) -> Option<&str> {
    let number = text.get(..3).filter(|t| t.eq_ignore_ascii_case("usb"))?;
    let digits = &text[number.len()..];
    (!digits.is_empty() && digits.len() <= 4 && digits.bytes().all(|b| b.is_ascii_digit()))
        .then_some(text)
}

/// O que não sai em papel nenhum.
fn is_paper(queue: &Queue) -> bool {
    const NOWHERE: [&str; 7] = [
        "portprompt:",
        "nul",
        "file:",
        "shrfax:",
        "xpsport:",
        "microsoft.office",
        "onenote",
    ];
    let port = queue.port.to_lowercase();
    // `TS003`: impressora emprestada de quem entrou por área de trabalho remota.
    let lent = port
        .strip_prefix("ts")
        .map_or(false, |rest| rest.bytes().all(|b| b.is_ascii_digit()));
    !lent && !NOWHERE.iter().any(|start| port.starts_with(start))
}

fn is_printer(device: &Device) -> bool {
    device.service.eq_ignore_ascii_case("usbprint")
        || device.id.to_lowercase().starts_with(r"usbprint\")
}

/// `USBPRINT\ELGINI9\7&2A&0&USB003`: o número da entrada vai no fim do nome do aparelho.
fn port_in_id(id: &str) -> Option<&str> {
    if !id.to_lowercase().starts_with(r"usbprint\") {
        return None;
    }
    usb_port(id.rsplit('&').next()?)
}

/// As entradas com impressora ligada, com o nome dela. São duas anotações do Windows, e uma basta:
/// o fim do nome do aparelho, e a lista que o próprio Windows usa para criar a entrada.
fn places(seen: &Seen) -> Vec<Place> {
    let here = |device: &&Device| device.problem == 0;
    let mut found: Vec<Place> = vec![];
    for device in seen.devices.iter().filter(here) {
        if let Some(port) = port_in_id(&device.id) {
            if !found.iter().any(|p| p.port.eq_ignore_ascii_case(port)) {
                found.push(Place {
                    port: port.to_uppercase(),
                    device: device.name.clone(),
                });
            }
        }
    }
    for known in &seen.ports {
        let device = seen
            .devices
            .iter()
            .filter(here)
            .find(|d| is_printer(d) && d.id.eq_ignore_ascii_case(&known.device));
        let (Some(port), Some(device)) = (usb_port(&known.port), device) else {
            continue;
        };
        if !found.iter().any(|p| p.port.eq_ignore_ascii_case(port)) {
            found.push(Place {
                port: port.to_uppercase(),
                device: device.name.clone(),
            });
        }
    }
    found.sort_by(|a, b| a.port.cmp(&b.port));
    found
}

/// `USB\VID_20D1&PID_7008\...` para `VID_20D1&PID_7008`: o modelo, seja em que entrada for.
fn model(seen: &Seen, port: &str) -> Option<String> {
    let models: Vec<String> = seen
        .ports
        .iter()
        .filter(|known| known.port.eq_ignore_ascii_case(port))
        .filter_map(|known| {
            let middle = known.device.split('\\').nth(1)?.to_uppercase();
            let mut pieces = middle.split('&');
            let (vendor, product) = (pieces.next()?, pieces.next()?);
            (vendor.starts_with("VID_") && product.starts_with("PID_"))
                .then(|| format!("{vendor}&{product}"))
        })
        .collect();
    // Duas impressoras já passaram por esta entrada: não diz qual é a da fila.
    let first = models.first()?.clone();
    models.iter().all(|m| *m == first).then_some(first)
}

fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn looks_like(queue: &Queue, device: &str) -> bool {
    let device = plain(device);
    device.len() >= 4
        && [&queue.name, &queue.driver].iter().any(|text| {
            let text = plain(text);
            text.len() >= 4 && (text.contains(&device) || device.contains(&text))
        })
}

fn aim(seen: &Seen, queue: &Queue, places: &[Place]) -> Aim {
    if usb_port(&queue.port).is_none() {
        return Aim::Other;
    }
    let is_live = |port: &str| places.iter().any(|p| p.port.eq_ignore_ascii_case(port));
    if is_live(&queue.port) {
        return Aim::Live;
    }
    let paper = || seen.queues.iter().filter(|q| is_paper(q));
    // Entrada que outra fila já usa é de outra impressora.
    let free: Vec<_> = places
        .iter()
        .filter(|p| {
            !paper().any(|q| {
                q.port.eq_ignore_ascii_case(&p.port)
                    && copy_of(seen, q).as_deref() != Some(&queue.name)
            })
        })
        .collect();
    if places.is_empty() {
        return Aim::Gone;
    }
    let only = |list: Vec<&&Place>| match list[..] {
        [one] => Some(Aim::Moved {
            to: one.port.clone(),
        }),
        _ => None,
    };
    // Mais de uma fila sem impressora: cada uma teria de provar que é ela.
    let lost = paper()
        .filter(|q| usb_port(&q.port).is_some() && !is_live(&q.port))
        .count();
    let old = model(seen, &queue.port);
    if let Some(old) = old {
        let twins = paper()
            .filter(|q| !is_live(&q.port) && model(seen, &q.port).as_deref() == Some(&old))
            .count();
        let same: Vec<_> = free
            .iter()
            .filter(|p| model(seen, &p.port).as_deref() == Some(&old))
            .collect();
        if twins == 1 {
            if let Some(found) = only(same) {
                return found;
            }
        }
        // O Windows lembra do modelo, e ele não está ligado: o que está é outra impressora.
        return Aim::Choose;
    }
    let named: Vec<_> = free
        .iter()
        .filter(|p| looks_like(queue, &p.device))
        .collect();
    if let Some(found) = only(named) {
        return found;
    }
    match free[..] {
        [one] if lost == 1 && places.len() == 1 => Aim::Moved {
            to: one.port.clone(),
        },
        _ => Aim::Choose,
    }
}

fn complaint(state: u32) -> Option<&'static str> {
    [
        (0x10, "Sem papel"),
        (0x8, "Papel enroscado"),
        (0x40_0000, "Tampa aberta"),
        (0x10_0000, "Esperando alguém mexer nela"),
        (0x2, "Com erro"),
    ]
    .iter()
    .find(|(bit, _)| state & bit != 0)
    .map(|(_, text)| *text)
}

pub fn printer_id(name: &str) -> String {
    starter_id("printer", name)
}

/// O que havia antes de cada conserto, e a última configuração boa. Fica no computador do posto.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    moves: HashMap<String, Move>,
    good: HashMap<String, Good>,
    created: Vec<String>,
    /// `LegacyDefaultPrinterMode` de antes, pela pessoa.
    legacy: HashMap<String, i64>,
    /// Os aparelhos de que tiramos a economia de energia.
    awake: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Move {
    from: String,
    to: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Good {
    driver: String,
    port: String,
    paper: String,
    at: u64,
}

/// Depois disto, foi alguém que tirou de propósito.
const MISSED_FOR: u64 = 30 * 24 * 60 * 60;

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

impl Memory {
    fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(&self, path: &Path) -> Option<()> {
        std::fs::write(path, serde_json::to_vec(self).ok()?).ok()
    }

    fn before(&self, queue: &Queue) -> Option<String> {
        self.moves
            .get(&queue.name)
            .filter(|last| last.to.eq_ignore_ascii_case(&queue.port))
            .map(|last| last.from.clone())
    }

    /// Anota as filas que estão certas agora, para saber refazer a que sumir.
    fn learn(&mut self, seen: &Seen, now: u64) {
        let places = places(seen);
        for queue in seen.queues.iter().filter(|q| is_paper(q)) {
            let fine = aim(seen, queue, &places) == Aim::Live && copy_of(seen, queue).is_none();
            if fine && !queue.driver.is_empty() {
                let good = Good {
                    driver: queue.driver.clone(),
                    port: queue.port.clone(),
                    paper: queue.paper.clone(),
                    at: now,
                };
                self.good.insert(queue.name.clone(), good);
            }
        }
        self.good
            .retain(|_, good| now.saturating_sub(good.at) < MISSED_FOR);
    }
}

pub struct Desk {
    printers: Box<dyn Printers>,
    memory: PathBuf,
}

impl Desk {
    pub fn new(printers: Box<dyn Printers>, memory: PathBuf) -> Self {
        Self { printers, memory }
    }

    pub fn look(&mut self) -> Result<Look, String> {
        let seen = self.printers.seen().ok_or(SILENT)?;
        let mut memory = Memory::load(&self.memory);
        let look = self.report(&seen, &memory);
        memory.learn(&seen, now());
        memory.save(&self.memory);
        Ok(look)
    }

    /// Uma vez por dia, sem ninguém pedir: só olha e anota.
    pub fn remember(&mut self) {
        if let Some(seen) = self.printers.seen().filter(|s| s.spooler == "Running") {
            let mut memory = Memory::load(&self.memory);
            memory.learn(&seen, now());
            memory.save(&self.memory);
        }
    }

    fn report(&self, seen: &Seen, memory: &Memory) -> Look {
        let mut look = report(seen, memory);
        for printer in &mut look.printers {
            printer.net = net_of(seen, &printer.port).map(|net| NetLook {
                answers: self.printers.answers(&net.host),
                host: net.host.clone(),
            });
        }
        look
    }

    /// Confere de novo antes de mexer: entre a pessoa olhar e mandar, alguém pode ter mudado o cabo.
    pub fn fix(&mut self, order: &Order) -> Result<String, String> {
        let seen = self.printers.seen().ok_or(SILENT)?;
        match order.action.as_str() {
            "spooler" => return self.start_spooler(&seen),
            "restart-spooler" => {
                self.printers.act(&Act::RestartSpooler)?;
                return self
                    .until(|seen| seen.spooler == "Running")
                    .map(|()| "Reiniciei o serviço de impressão".to_owned())
                    .ok_or_else(|| "O serviço de impressão não voltou".to_owned());
            }
            "device" => return self.device(&seen, &order.target),
            "create" => return self.create(&seen, &order.target),
            "default" => return self.keep_default(&seen, order.on),
            "power" => return self.power(&seen, &order.target, order.on),
            _ => {}
        }
        let queue = find(&seen, &order.target)?;
        let name = queue.name.clone();
        match order.action.as_str() {
            "port" => self.point(&seen, queue, &order.port),
            "back" => match Memory::load(&self.memory).before(queue) {
                Some(port) => self.point(&seen, queue, &port),
                None => Err("Não há o que desfazer nesta impressora".to_owned()),
            },
            "address" => self.address(queue, &order.host),
            "remove" => self.remove(&name),
            "resume" => {
                self.printers.act(&Act::Resume {
                    queue: name.clone(),
                })?;
                self.until(|seen| queue_of(seen, &name).map_or(false, |q| q.state & PAUSED == 0))
                    .map(|()| format!("Tirei a {name} da pausa"))
                    .ok_or_else(|| "A impressora continua em pausa".to_owned())
            }
            "online" => {
                self.printers.act(&Act::Online {
                    queue: name.clone(),
                })?;
                self.until(|seen| queue_of(seen, &name).map_or(false, |q| !q.offline))
                    .map(|()| format!("Tirei a {name} do modo offline"))
                    .ok_or_else(|| "A impressora continua offline".to_owned())
            }
            "job" => {
                if !queue.jobs.iter().any(|job| job.id == order.job) {
                    return Ok("Esta impressão já tinha saído da fila".to_owned());
                }
                self.drop_job(&name, order.job)?;
                Ok(format!("Apaguei uma impressão presa da {name}"))
            }
            _ => Err("O Ao Lado deste computador é antigo e não sabe fazer isto.".to_owned()),
        }
    }

    /// Um papel curto, para quem está lá ler o número de volta. Nunca diz que saiu.
    pub fn test(&mut self, target: &str, code: &str, when: &str) -> Result<String, String> {
        let seen = self.printers.seen().ok_or(SILENT)?;
        if seen.spooler != "Running" {
            return Err("O serviço de impressão está parado".to_owned());
        }
        let name = find(&seen, target)?.name.clone();
        let job = self.printers.raw(&name, &paper(code, when)?)?;
        let gone = |seen: &Seen| {
            queue_of(seen, &name).map_or(false, |q| !q.jobs.iter().any(|j| j.id == job))
        };
        if self.until(gone).is_some() {
            return Ok("O Windows mandou para a impressora".to_owned());
        }
        // O teste preso sairia depois, no meio do atendimento.
        self.drop_job(&name, job).ok();
        Err("O teste ficou preso na fila e não chegou à impressora".to_owned())
    }

    fn start_spooler(&mut self, seen: &Seen) -> Result<String, String> {
        if seen.spooler == "Running" {
            return Ok("Já estava ligado".to_owned());
        }
        self.printers.act(&Act::StartSpooler)?;
        self.until(|seen| seen.spooler == "Running")
            .map(|()| "Liguei o serviço de impressão".to_owned())
            .ok_or_else(|| "O serviço de impressão não ligou".to_owned())
    }

    fn device(&mut self, seen: &Seen, target: &str) -> Result<String, String> {
        let device = seen
            .devices
            .iter()
            .find(|d| printer_id(&d.id) == target && d.problem != 0)
            .ok_or(CHANGED)?;
        // Cabo conversor e concentrador não se religam daqui: a pista pode estar neles.
        if !fixable(device) {
            return Err("Este aparelho não se conserta daqui.".to_owned());
        }
        let id = device.id.clone();
        self.printers.act(&if device.problem == 22 {
            Act::Enable { device: id.clone() }
        } else {
            Act::Restart { device: id.clone() }
        })?;
        self.until(|seen| !seen.devices.iter().any(|d| d.id == id && d.problem != 0))
            .map(|()| format!("Religuei {}", device.name))
            .ok_or_else(|| "Religuei, e o defeito continua. Troque o cabo de entrada".to_owned())
    }

    fn point(&mut self, seen: &Seen, queue: &Queue, port: &str) -> Result<String, String> {
        let mut memory = Memory::load(&self.memory);
        let (name, from) = (queue.name.clone(), queue.port.clone());
        if from.eq_ignore_ascii_case(port) {
            return Ok(format!("A {name} já manda para a {port}"));
        }
        let back = memory.before(queue).as_deref() == Some(port);
        // Voltar atrás vale para rede também. De resto, só uma entrada USB por outra.
        if !back && (usb_port(&from).is_none() || usb_port(port).is_none()) {
            return Err("Daqui só se troca uma entrada USB por outra.".to_owned());
        }
        let live = places(seen)
            .iter()
            .any(|p| p.port.eq_ignore_ascii_case(port));
        if !live && !back {
            return Err(format!(
                "Não há mais impressora na {port}. Confira de novo."
            ));
        }
        self.printers.act(&Act::Point {
            queue: name.clone(),
            port: port.to_owned(),
        })?;
        self.until(|seen| {
            queue_of(seen, &name).map_or(false, |q| q.port.eq_ignore_ascii_case(port))
        })
        .ok_or("O Windows não aceitou a troca de entrada")?;
        let last = Move {
            from: from.clone(),
            to: port.to_owned(),
        };
        memory.moves.insert(name.clone(), last);
        memory.save(&self.memory);
        Ok(format!("Troquei a {name} da {from} para a {port}"))
    }

    /// Só a impressora que já esteve aqui, com o driver que já está no Windows.
    fn create(&mut self, seen: &Seen, target: &str) -> Result<String, String> {
        let mut memory = Memory::load(&self.memory);
        let found = missing(seen, &memory)
            .into_iter()
            .find(|m| m.id == target)
            .ok_or(CHANGED)?;
        if !found.has_driver {
            return Err("O driver dela não está mais no Windows. Instale de novo.".to_owned());
        }
        let port = found
            .to
            .ok_or("Não dá para saber em que entrada ela está. Ligue só ela e confira de novo.")?;
        let name = found.name;
        self.printers.act(&Act::Create {
            queue: name.clone(),
            driver: found.driver,
            port: port.clone(),
        })?;
        self.until(|seen| {
            queue_of(seen, &name).map_or(false, |q| q.port.eq_ignore_ascii_case(&port))
        })
        .ok_or("O Windows não aceitou criar a impressora")?;
        memory.created.push(name.clone());
        memory.save(&self.memory);
        Ok(format!("Pus a {name} de volta, na {port}"))
    }

    fn remove(&mut self, name: &str) -> Result<String, String> {
        let mut memory = Memory::load(&self.memory);
        if !memory.created.iter().any(|made| made == name) {
            return Err("Daqui só se tira a impressora que o Ao Lado criou.".to_owned());
        }
        self.printers.act(&Act::Remove {
            queue: name.to_owned(),
        })?;
        self.until(|seen| queue_of(seen, name).is_none())
            .ok_or("O Windows não tirou a impressora")?;
        memory.created.retain(|made| made != name);
        // Senão ela apareceria como sumida na hora.
        memory.good.remove(name);
        memory.save(&self.memory);
        Ok(format!("Tirei a {name} que tinha criado"))
    }

    /// `keep`: a padrão fica a que a pessoa escolheu. Sem ele, volta ao que era.
    fn keep_default(&mut self, seen: &Seen, keep: bool) -> Result<String, String> {
        let user = seen.user.clone().filter(|u| is_person(&u.sid)).ok_or(
            "Não dá para saber quem está usando o computador. Entre no Windows com uma pessoa só.",
        )?;
        let mut memory = Memory::load(&self.memory);
        let value = if keep {
            1
        } else {
            *memory
                .legacy
                .get(&user.sid)
                .ok_or("Não há o que desfazer aqui")?
        };
        if user.legacy != value {
            self.printers.act(&Act::Legacy {
                sid: user.sid.clone(),
                value,
            })?;
            self.until(|seen| seen.user.as_ref().map_or(false, |u| u.legacy == value))
                .ok_or("O Windows não guardou a mudança")?;
        }
        if keep && user.legacy != 1 {
            memory.legacy.insert(user.sid, user.legacy);
        } else if !keep {
            memory.legacy.remove(&user.sid);
        }
        memory.save(&self.memory);
        Ok(if keep {
            "O Windows não troca mais a impressora padrão sozinho"
        } else {
            "O Windows voltou a cuidar da impressora padrão"
        }
        .to_owned())
    }

    /// Só a impressora: o plano de energia do computador fica como está.
    fn power(&mut self, seen: &Seen, target: &str, sleeps: bool) -> Result<String, String> {
        let device = seen
            .devices
            .iter()
            .find(|d| is_printer(d) && printer_id(&d.id) == target)
            .ok_or(CHANGED)?;
        let mut memory = Memory::load(&self.memory);
        let ours = memory.awake.contains(&device.id);
        let was = device
            .sleeps
            .ok_or("O Windows não deixa mudar a energia deste aparelho")?;
        if sleeps && !ours {
            return Err("Não há o que desfazer aqui".to_owned());
        }
        let id = device.id.clone();
        if was != sleeps {
            self.printers.act(&Act::Power {
                device: id.clone(),
                sleeps,
            })?;
            self.until(|seen| {
                seen.devices
                    .iter()
                    .any(|d| d.id == id && d.sleeps == Some(sleeps))
            })
            .ok_or("O Windows não guardou a mudança")?;
        }
        memory.awake.retain(|known| *known != id);
        if !sleeps && was {
            memory.awake.push(id);
        }
        memory.save(&self.memory);
        Ok(if sleeps {
            "O Windows voltou a poder desligar a impressora para economizar"
        } else {
            "O Windows não desliga mais a impressora para economizar"
        }
        .to_owned())
    }

    /// O endereço que a pessoa leu na impressora. Só vale se alguém atender nele.
    fn address(&mut self, queue: &Queue, host: &str) -> Result<String, String> {
        let host = local_address(host).ok_or("Este endereço não é da rede do posto.")?;
        let (name, from) = (queue.name.clone(), queue.port.clone());
        if usb_port(&from).is_some() || from.to_lowercase().starts_with("com") {
            return Err("Esta impressora não é de rede.".to_owned());
        }
        if !self.printers.answers(&host) {
            return Err(format!(
                "Nenhuma impressora atende em {host}. Confira o número no papel de teste dela."
            ));
        }
        let mut memory = Memory::load(&self.memory);
        self.printers.act(&Act::Address {
            queue: name.clone(),
            host: host.clone(),
        })?;
        let mut to = String::new();
        let moved = |seen: &Seen| {
            queue_of(seen, &name)
                .and_then(|q| net_of(seen, &q.port))
                .filter(|net| net.host == host)
                .map(|net| net.port.clone())
        };
        for _ in 0..4 {
            if let Some(port) = self.printers.seen().as_ref().and_then(moved) {
                to = port;
                break;
            }
            std::thread::sleep(self.printers.breath());
        }
        if to.is_empty() {
            return Err("O Windows não aceitou o endereço novo".to_owned());
        }
        memory.moves.insert(name.clone(), Move { from, to });
        memory.save(&self.memory);
        Ok(format!("A {name} agora imprime em {host}"))
    }

    fn drop_job(&mut self, queue: &str, job: u32) -> Result<(), String> {
        self.printers.act(&Act::Drop {
            queue: queue.to_owned(),
            job,
        })?;
        self.until(|seen| {
            queue_of(seen, queue).map_or(false, |q| !q.jobs.iter().any(|j| j.id == job))
        })
        .ok_or_else(|| "O Windows não soltou esta impressão. Reinicie o serviço".to_owned())
    }

    fn until(&mut self, done: impl Fn(&Seen) -> bool) -> Option<()> {
        for turn in 0..4 {
            if turn > 0 {
                std::thread::sleep(self.printers.breath());
            }
            if self.printers.seen().as_ref().map_or(false, &done) {
                return Some(());
            }
        }
        None
    }
}

fn queue_of<'a>(seen: &'a Seen, name: &str) -> Option<&'a Queue> {
    seen.queues.iter().find(|q| q.name == name)
}

fn find<'a>(seen: &'a Seen, id: &str) -> Result<&'a Queue, String> {
    seen.queues
        .iter()
        .find(|q| is_paper(q) && printer_id(&q.name) == id)
        .ok_or_else(|| CHANGED.to_owned())
}

/// `ELGIN i9 (Cópia 1)`: o que o Windows cria quando o cabo muda de entrada.
fn copy_of(seen: &Seen, queue: &Queue) -> Option<String> {
    let inside = queue.name.trim_end().strip_suffix(')')?;
    let (base, mark) = inside.rsplit_once('(')?;
    let mark = plain(&mark.replace(['ó', 'Ó'], "o"));
    let number = ["copiar", "copia", "copy"]
        .iter()
        .find_map(|word| mark.strip_prefix(word))?;
    let base = base.trim_end();
    (number.bytes().all(|b| b.is_ascii_digit())
        && seen
            .queues
            .iter()
            .any(|q| q.name == base && q.driver == queue.driver))
    .then(|| base.to_owned())
}

/// As que estavam certas há pouco e não aparecem mais.
fn missing(seen: &Seen, memory: &Memory) -> Vec<Missing> {
    if seen.spooler != "Running" {
        return vec![];
    }
    let gone: Vec<_> = memory
        .good
        .iter()
        .filter(|(name, _)| queue_of(seen, name).is_none())
        .collect();
    let places = places(seen);
    let free: Vec<_> = places
        .iter()
        .filter(|p| {
            !seen
                .queues
                .iter()
                .any(|q| q.port.eq_ignore_ascii_case(&p.port))
        })
        .collect();
    let mut found: Vec<_> = gone
        .iter()
        .map(|(name, good)| Missing {
            id: printer_id(name),
            name: (*name).clone(),
            driver: good.driver.clone(),
            // Uma sumida e uma entrada sem dona: só pode ser ela.
            to: match free[..] {
                [one] if gone.len() == 1 => Some(one.port.clone()),
                _ => None,
            },
            has_driver: seen.drivers.iter().any(|driver| *driver == good.driver),
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

fn net_of<'a>(seen: &'a Seen, port: &str) -> Option<&'a Net> {
    seen.nets
        .iter()
        .find(|net| net.port.eq_ignore_ascii_case(port) && !net.host.is_empty())
}

/// Só endereço de rede de dentro: daqui não se bate em porta da internet.
fn local_address(text: &str) -> Option<String> {
    let address: std::net::Ipv4Addr = text.trim().parse().ok()?;
    let [.., last] = address.octets();
    (address.is_private() && last != 0 && last != 255).then(|| address.to_string())
}

/// 9100 é onde impressora de rede atende.
fn answers(host: &str) -> bool {
    let Some(address) = local_address(host).and_then(|h| h.parse().ok()) else {
        return false;
    };
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::new(address, 9100),
        Duration::from_secs(2),
    )
    .is_ok()
}

fn is_person(sid: &str) -> bool {
    sid.strip_prefix("S-1-5-21-").map_or(false, |rest| {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit() || b == b'-')
    })
}

fn short_paper(queue: &Queue) -> Option<ShortPaper> {
    let now = plain(&queue.paper.replace(['í', 'Í'], "i"));
    let office = ["a4", "letter", "carta", "legal", "oficio"]
        .iter()
        .any(|name| now.starts_with(name));
    let roll = queue.papers.iter().find(|name| {
        let name = name.to_lowercase();
        [
            "roll", "bobina", "receipt", "80mm", "80 mm", "80 x", "80x", "58mm", "58 mm", "58 x",
            "58x",
        ]
        .iter()
        .any(|part| name.contains(part))
    })?;
    office.then(|| ShortPaper {
        now: queue.paper.clone(),
        roll: roll.clone(),
    })
}

/// As atualizações de agosto a outubro de 2026 quebraram driver RAW e Generic / Text Only. A
/// KB5127648, de 13/10/2026, conserta. A faixa é a das duas: não prova que é esta a causa.
fn flawed_windows(build: u32, ubr: u32) -> bool {
    match build {
        26100 | 26200 => (9168..9711).contains(&ubr),
        26300 => ubr < 9711,
        _ => false,
    }
}

fn fixable(device: &Device) -> bool {
    is_printer(device) && PASSING.contains(&device.problem)
}

/// "THIS IS NOT PROLIFIC PL2303..." vira o nome do aparelho no Windows.
fn refused_by_prolific(device: &Device) -> bool {
    let name = device.name.to_uppercase();
    ["NOT PROLIFIC", "PHASED OUT", "DO NOT SUPPORT WINDOWS"]
        .iter()
        .any(|text| name.contains(text))
}

fn report(seen: &Seen, memory: &Memory) -> Look {
    let places = places(seen);
    let printers = seen
        .queues
        .iter()
        .filter(|q| is_paper(q))
        .map(|queue| Printer {
            id: printer_id(&queue.name),
            name: queue.name.clone(),
            port: queue.port.clone(),
            driver: queue.driver.clone(),
            version: queue.version.clone(),
            aim: aim(seen, queue, &places),
            before: memory.before(queue),
            offline: queue.offline || queue.state & OFFLINE != 0,
            paused: queue.state & PAUSED != 0,
            complaint: complaint(queue.state),
            jobs: queue
                .jobs
                .iter()
                .map(|job| Job {
                    id: job.id,
                    minutes: job.minutes.max(0),
                    stuck: job.mask & JOB_TROUBLE != 0 || job.minutes >= JOB_LATE,
                })
                .collect(),
            copy_of: copy_of(seen, queue),
            short_paper: short_paper(queue),
            net: None,
            created: memory.created.contains(&queue.name),
        })
        .collect();
    Look {
        spooler: seen.spooler == "Running",
        printers,
        places,
        broken: seen
            .devices
            .iter()
            .filter(|d| d.problem != 0 && d.problem != 45)
            .map(|d| Broken {
                id: printer_id(&d.id),
                name: d.name.clone(),
                problem: d.problem,
                fixable: fixable(d),
            })
            .collect(),
        prolific: seen.devices.iter().any(refused_by_prolific),
        missing: missing(seen, memory),
        naps: seen
            .devices
            .iter()
            .filter(|d| is_printer(d) && d.problem == 0)
            .filter_map(|d| {
                let (sleeps, ours) = (d.sleeps?, memory.awake.contains(&d.id));
                (sleeps || ours).then(|| Nap {
                    id: printer_id(&d.id),
                    name: d.name.clone(),
                    sleeps,
                    ours,
                })
            })
            .collect(),
        default: seen
            .user
            .as_ref()
            .filter(|u| is_person(&u.sid))
            .map(|u| DefaultPrinter {
                name: u.printer.clone(),
                wanders: u.legacy != 1,
                ours: memory.legacy.contains_key(&u.sid),
            }),
        flawed_windows: flawed_windows(seen.build, seen.ubr),
    }
}

/// Sem acento, que muda de uma marca para outra, e sem cortar nem abrir nada: só texto e papel
/// bastante para rasgar.
fn paper(code: &str, when: &str) -> Result<Vec<u8>, String> {
    let fine = |text: &str, more: &str| {
        text.len() <= 20 && text.chars().all(|c| c.is_ascii_digit() || more.contains(c))
    };
    if code.len() != 3 || !fine(code, "") || !fine(when, "/: ") {
        return Err("Teste inválido.".to_owned());
    }
    let mut bytes = b"\x1b@".to_vec();
    bytes.extend_from_slice(
        format!(
            "\n================================\nTESTE AO LADO\nNAO E DOCUMENTO FISCAL\n{when}\n\nLeia este numero para quem\nesta te ajudando:\n\n          {}\n\n================================\n\n\n\n\n\n\n",
            code.chars().map(String::from).collect::<Vec<_>>().join(" ")
        )
        .as_bytes(),
    );
    Ok(bytes)
}

const START: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8;";

/// O que `Seen` lê. O nome do documento e de quem mandou ficam lá: podem ser de cliente.
pub fn look_script() -> String {
    format!(
        r"{START}$ErrorActionPreference='SilentlyContinue';$pw=@{{}};Get-CimInstance -Namespace root/wmi -ClassName MSPower_DeviceEnable|%{{$pw[(([string]$_.InstanceName) -replace '_\d+$','').ToUpper()]=[bool]$_.Enable}};$dv=@(Get-CimInstance Win32_PnPEntity|?{{$_.DeviceID -like 'USBPRINT\*' -or $_.Service -eq 'usbprint' -or $_.DeviceID -like '*VID_067B*' -or ($_.DeviceID -like 'USB\*' -and $_.ConfigManagerErrorCode -ne 0)}}|%{{[ordered]@{{id=[string]$_.DeviceID;name=[string]$_.Name;service=[string]$_.Service;problem=[int]$_.ConfigManagerErrorCode;sleeps=$pw[([string]$_.DeviceID).ToUpper()]}}}});$pt=@(Get-ChildItem -LiteralPath 'HKLM:\SYSTEM\CurrentControlSet\Control\DeviceClasses\{{28d78fad-5a12-11d1-ae5b-0000f803a8c2}}'|%{{$d=(Get-ItemProperty -LiteralPath $_.PSPath).DeviceInstance;$p=Get-ItemProperty -LiteralPath ($_.PSPath+'\#\Device Parameters');if($d -and $p.'Port Number'){{$b=$p.'Base Name';if(!$b){{$b='USB'}};[ordered]@{{port=('{{0}}{{1:000}}' -f $b,[int]$p.'Port Number');device=[string]$d}}}}}});$vr=@{{}};$dr=@();Get-PrinterDriver|%{{$dr+=[string]$_.Name;$n=[uint64]$_.DriverVersion;$vr[[string]$_.Name]=((48,32,16,0|%{{($n -shr $_) -band 65535}}) -join '.')}};$jb=@(Get-CimInstance Win32_PrintJob);$pc=@{{}};Get-CimInstance Win32_PrinterConfiguration|%{{$pc[[string]$_.Name]=[string]$_.PaperSize}};$nt=@(Get-PrinterPort|?{{$_.PrinterHostAddress}}|%{{[ordered]@{{port=[string]$_.Name;host=[string]$_.PrinterHostAddress}}}});$cv=Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion';$sd=@(Get-CimInstance Win32_Process|?{{$_.Name -eq 'explorer.exe'}}|%{{[string]($_|Invoke-CimMethod -MethodName GetOwnerSid).Sid}}|Sort-Object -Unique);$us=$null;if($sd.Count -eq 1 -and $sd[0]){{$w=Get-ItemProperty -LiteralPath ('Registry::HKEY_USERS\'+$sd[0]+'\Software\Microsoft\Windows NT\CurrentVersion\Windows');$us=[ordered]@{{sid=$sd[0];legacy=$(if($null -eq $w.LegacyDefaultPrinterMode){{-1}}else{{[int64]$w.LegacyDefaultPrinterMode}});printer=(([string]$w.Device) -split ',')[0]}}}};$qu=@(Get-CimInstance Win32_Printer|%{{$q=[string]$_.Name;[ordered]@{{name=$q;port=[string]$_.PortName;driver=[string]$_.DriverName;version=[string]$vr[[string]$_.DriverName];offline=[bool]$_.WorkOffline;state=[uint32]$_.PrinterState;paper=[string]$pc[$q];papers=@($_.PrinterPaperNames|?{{$_}}|%{{[string]$_}});jobs=@($jb|?{{($_.Name -replace ', \d+$','') -ceq $q}}|%{{[ordered]@{{id=[uint32]$_.JobId;mask=[uint32]$_.StatusMask;minutes=$(if($_.TimeSubmitted){{[int]((Get-Date)-$_.TimeSubmitted).TotalMinutes}}else{{0}})}}}})}}}});ConvertTo-Json -Depth 5 -Compress ([ordered]@{{spooler=[string](Get-Service -Name Spooler).Status;queues=$qu;devices=$dv;ports=$pt;build=[uint32]$cv.CurrentBuild;ubr=[uint32]$cv.UBR;drivers=$dr;nets=$nt;user=$us}});exit 0"
    )
}

/// Os nomes vêm do Windows, e quem usa o computador escolhe alguns: vão embaralhados, para nenhum
/// virar comando.
pub(crate) fn hidden(text: &str) -> String {
    format!(
        "([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{}')))",
        STANDARD.encode(text)
    )
}

/// Termina com `feito`: sem isso, não deu certo.
pub fn act_script(act: &Act) -> String {
    let queue = |name: &str| {
        format!(
            "$n={};$q=@(Get-CimInstance Win32_Printer|?{{$_.Name -ceq $n}});if($q.Count -ne 1){{exit 1}};",
            hidden(name)
        )
    };
    let body = match act {
        Act::StartSpooler => "Start-Service -Name Spooler;".to_owned(),
        // Quem depende dele volta junto, e o que está na fila continua nela.
        Act::RestartSpooler => "Restart-Service -Name Spooler -Force;".to_owned(),
        Act::Point { queue, port } => format!(
            "$n={};$p={};$q=@(Get-Printer|?{{$_.Name -ceq $n}});if($q.Count -ne 1){{exit 1}};$q|Set-Printer -PortName $p;",
            hidden(queue),
            hidden(port)
        ),
        Act::Resume { queue: name } => format!(
            "{}$r=$q[0]|Invoke-CimMethod -MethodName Resume;if($r.ReturnValue -ne 0){{exit 1}};",
            queue(name)
        ),
        Act::Online { queue: name } => format!(
            "{}$q[0]|Set-CimInstance -Property @{{WorkOffline=$false}};",
            queue(name)
        ),
        Act::Drop { queue: name, job } => format!(
            "$n={};@(Get-CimInstance Win32_PrintJob|?{{$_.JobId -eq {job} -and ($_.Name -replace ', \\d+$','') -ceq $n}})|Remove-CimInstance;",
            hidden(name)
        ),
        Act::Enable { device } => format!(
            "$d={};Enable-PnpDevice -InstanceId $d -Confirm:$false;",
            hidden(device)
        ),
        // Falhando ao desligar, ainda assim tenta ligar: pior que o defeito é deixar desativado.
        Act::Restart { device } => format!(
            "$d={};try{{Disable-PnpDevice -InstanceId $d -Confirm:$false}}finally{{Enable-PnpDevice -InstanceId $d -Confirm:$false}};",
            hidden(device)
        ),
        Act::Create {
            queue,
            driver,
            port,
        } => format!(
            "Add-Printer -Name {} -DriverName {} -PortName {};",
            hidden(queue),
            hidden(driver),
            hidden(port)
        ),
        Act::Remove { queue } => format!(
            "$n={};$q=@(Get-Printer|?{{$_.Name -ceq $n}});if($q.Count -ne 1){{exit 1}};$q|Remove-Printer -Confirm:$false;",
            hidden(queue)
        ),
        Act::Legacy { sid, value } => {
            let key = format!(
                "$k='Registry::HKEY_USERS\\'+{}+'\\Software\\Microsoft\\Windows NT\\CurrentVersion\\Windows';",
                hidden(sid)
            );
            if *value < 0 {
                format!("{key}Remove-ItemProperty -LiteralPath $k -Name LegacyDefaultPrinterMode;")
            } else {
                format!("{key}New-ItemProperty -LiteralPath $k -Name LegacyDefaultPrinterMode -PropertyType DWord -Value {value} -Force|Out-Null;")
            }
        }
        Act::Power { device, sleeps } => format!(
            "$d={};$q=@(Get-CimInstance -Namespace root/wmi -ClassName MSPower_DeviceEnable|?{{(([string]$_.InstanceName) -replace '_\\d+$','') -eq $d}});if($q.Count -ne 1){{exit 1}};$q[0]|Set-CimInstance -Property @{{Enable=${sleeps}}};",
            hidden(device)
        ),
        // Sem consultar o estado pela rede, que é o que faz aparecer offline sem estar.
        Act::Address { queue, host } => format!(
            "$n={};$h={};$q=@(Get-Printer|?{{$_.Name -ceq $n}});if($q.Count -ne 1){{exit 1}};$p='IP_'+$h;if(-not @(Get-PrinterPort|?{{$_.Name -eq $p}}).Count){{Add-PrinterPort -Name $p -PrinterHostAddress $h}};$q|Set-Printer -PortName $p;",
            hidden(queue),
            hidden(host)
        ),
    };
    format!("{START}$ErrorActionPreference='Stop';try{{{body}'feito'}}catch{{exit 1}};exit 0")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    const I9: &str = r"USB\VID_20D1&PID_7008\A1";
    const I9_MOVED: &str = r"USB\VID_20D1&PID_7008\7&9&0&2";
    const EPSON: &str = r"USB\VID_04B8&PID_0202\B2";

    fn queue(name: &str, port: &str) -> Queue {
        Queue {
            name: name.into(),
            port: port.into(),
            ..Queue::default()
        }
    }
    fn device(id: &str, name: &str) -> Device {
        Device {
            id: id.into(),
            name: name.into(),
            service: "usbprint".into(),
            ..Device::default()
        }
    }
    fn port(port: &str, device: &str) -> Port {
        Port {
            port: port.into(),
            device: device.into(),
        }
    }
    fn seen(queues: Vec<Queue>, devices: Vec<Device>, ports: Vec<Port>) -> Seen {
        Seen {
            spooler: "Running".into(),
            queues,
            devices,
            ports,
            ..Seen::default()
        }
    }
    fn aims(seen: &Seen) -> Vec<Aim> {
        let look = report(seen, &Memory::default());
        look.printers.into_iter().map(|p| p.aim).collect()
    }
    fn moved(to: &str) -> Aim {
        Aim::Moved { to: to.into() }
    }

    #[test]
    fn acha_a_entrada_para_onde_o_cabo_foi() {
        // As entradas antigas continuam anotadas, e a da impressora é a do aparelho ligado.
        let case = seen(
            vec![
                queue("ELGIN i9", "USB001"),
                queue("Microsoft Print to PDF", "PORTPROMPT:"),
            ],
            vec![device(I9_MOVED, "Suporte para Impressão USB")],
            vec![port("USB001", I9), port("USB003", I9_MOVED)],
        );
        assert_eq!(aims(&case), [moved("USB003")]);
        // Windows que não anota a lista: o número vem no nome do aparelho.
        let case = seen(
            vec![queue("Cupom", "USB001")],
            vec![device(r"USBPRINT\ELGINI9\7&2A&0&USB004", "ELGIN i9")],
            vec![],
        );
        assert_eq!(aims(&case), [moved("USB004")]);
        assert_eq!(
            report(&case, &Memory::default()).places[0].device,
            "ELGIN i9"
        );
    }

    #[test]
    fn le_a_resposta_do_powershell() {
        // Saída do próprio `look_script`, num PowerShell de verdade com um Windows de mentira.
        let text = r#"{"spooler":"Running","queues":[{"name":"Caixa 'ç'","port":"USB001","driver":"ELGIN i9 Driver","version":"1.13.0.0","offline":true,"state":129,"jobs":[{"id":12,"mask":2,"minutes":14}]},{"name":"PDF","port":"PORTPROMPT:","driver":"x","version":"","offline":false,"state":0,"jobs":[]}],"devices":[{"id":"USB\\VID_20D1&PID_7008\\7&9&0&2","name":"Suporte para Impressão USB","service":"usbprint","problem":0},{"id":"USBPRINT\\ELGINI9\\7&2A&0&USB012","name":"ELGIN i9","service":"","problem":0},{"id":"USB\\VID_067B&PID_2303\\5","name":"THIS IS NOT PROLIFIC PL2303. PLEASE CONTACT YOUR SUPPLIER.","service":"Ser2pl","problem":10}],"ports":[{"port":"USB001","device":"USB\\VID_20D1&PID_7008\\A1"},{"port":"USB012","device":"USB\\VID_20D1&PID_7008\\7&9&0&2"}]}"#;
        let seen: Seen = serde_json::from_str(text).unwrap();
        let look = report(&seen, &Memory::default());
        assert_eq!(look.printers.len(), 1);
        assert_eq!(look.printers[0].aim, moved("USB012"));
        assert!(look.prolific && look.printers[0].jobs[0].stuck);
        // Nome do documento e de quem mandou nem são pedidos.
        let script = look_script();
        assert!(!script.contains("$_.Document") && !script.contains("$_.Owner"));
        // Aspas duplas se perderiam no caminho até o programa.
        assert!(!script.contains('"') && !act_script(&Act::RestartSpooler).contains('"'));
    }

    #[test]
    fn na_duvida_quem_escolhe_e_a_pessoa() {
        let both = || {
            vec![
                device(r"USBPRINT\ELGINI9\7&2A&0&USB003", "ELGIN i9"),
                device(r"USBPRINT\EPSONTM-T20\7&3A&0&USB005", "EPSON TM-T20"),
            ]
        };
        // Duas ligadas, e o nome da fila não diz qual é.
        let case = seen(vec![queue("Cupom", "USB001")], both(), vec![]);
        assert_eq!(aims(&case), [Aim::Choose]);
        // O nome diz.
        let case = seen(
            vec![
                queue("EPSON TM-T20 Receipt", "USB001"),
                queue("ELGIN i9", "USB002"),
            ],
            both(),
            vec![],
        );
        assert_eq!(aims(&case), [moved("USB005"), moved("USB003")]);
        // A entrada já é de outra fila.
        let case = seen(
            vec![queue("ELGIN i9", "USB003"), queue("Cozinha", "USB001")],
            vec![device(r"USBPRINT\ELGINI9\7&2A&0&USB003", "ELGIN i9")],
            vec![],
        );
        assert_eq!(aims(&case), [Aim::Live, Aim::Choose]);
        // O Windows lembra que nesta entrada era uma Epson, e só há uma Elgin ligada.
        let case = seen(
            vec![queue("Caixa", "USB001")],
            vec![device(I9, "USB")],
            vec![port("USB001", EPSON), port("USB003", I9)],
        );
        assert_eq!(aims(&case), [Aim::Choose]);
        // Duas filas perdidas do mesmo modelo, e uma só ligada.
        let twin = r"USB\VID_20D1&PID_7008\C3";
        let case = seen(
            vec![queue("Caixa 1", "USB001"), queue("Caixa 2", "USB002")],
            vec![device(I9_MOVED, "USB")],
            vec![
                port("USB001", I9),
                port("USB002", twin),
                port("USB003", I9_MOVED),
            ],
        );
        assert_eq!(aims(&case), [Aim::Choose, Aim::Choose]);
    }

    #[test]
    fn com_e_rede_nao_sao_da_conta_daqui_e_desligada_e_desligada() {
        let case = seen(
            vec![
                queue("ELGIN i9", "COM3"),
                queue("Escritório", "192.168.1.9"),
                queue("Caixa", "USB001"),
                queue("Fax", "SHRFAX:"),
                queue("Emprestada", "TS003"),
            ],
            vec![],
            vec![port("USB001", I9)],
        );
        assert_eq!(aims(&case), [Aim::Other, Aim::Other, Aim::Gone]);
        // Com defeito não conta como ligada.
        let mut broken = device(I9, "USB");
        broken.problem = 43;
        let case = seen(
            vec![queue("Caixa", "USB001")],
            vec![broken],
            vec![port("USB001", I9)],
        );
        assert_eq!(aims(&case), [Aim::Gone]);
    }

    #[test]
    fn conta_o_que_prende_e_o_que_a_impressora_reclama() {
        let mut q = queue("ELGIN i9", "USB001");
        q.state = 0x1 | 0x80 | 0x10;
        q.jobs = vec![
            RawJob {
                id: 7,
                mask: 0x10,
                minutes: 0,
            },
            RawJob {
                id: 8,
                mask: 0x12,
                minutes: 0,
            },
            RawJob {
                id: 9,
                mask: 0,
                minutes: 14,
            },
        ];
        let mut com = device(
            r"USB\VID_067B&PID_2303\5",
            "THIS IS NOT PROLIFIC PL2303. PLEASE CONTACT YOUR SUPPLIER.",
        );
        com.service = "Ser2pl".into();
        com.problem = 10;
        let look = report(&seen(vec![q], vec![com], vec![]), &Memory::default());
        let p = &look.printers[0];
        assert!(p.paused && p.offline);
        assert_eq!(p.complaint, Some("Sem papel"));
        let stuck: Vec<_> = p.jobs.iter().map(|j| j.stuck).collect();
        assert_eq!(stuck, [false, true, true]);
        assert!(look.prolific);
        // O cabo conversor pode ser o do concentrador.
        assert!(!look.broken[0].fixable);
    }

    #[derive(Default)]
    struct Windows {
        seen: Seen,
        acts: Vec<Act>,
        /// Aceita a ordem e não cumpre.
        stubborn: bool,
        printed: Vec<u8>,
        jammed: bool,
    }
    struct Fake(Rc<RefCell<Windows>>);
    impl Printers for Fake {
        fn seen(&mut self) -> Option<Seen> {
            Some(self.0.borrow().seen.clone())
        }
        fn act(&mut self, act: &Act) -> Result<(), String> {
            let mut w = self.0.borrow_mut();
            w.acts.push(act.clone());
            if w.stubborn {
                return Ok(());
            }
            match act {
                Act::StartSpooler | Act::RestartSpooler => w.seen.spooler = "Running".into(),
                Act::Point { queue, port } => {
                    for q in w.seen.queues.iter_mut().filter(|q| q.name == *queue) {
                        q.port = port.clone();
                    }
                }
                Act::Drop { job, .. } => {
                    for q in &mut w.seen.queues {
                        q.jobs.retain(|j| j.id != *job);
                    }
                }
                Act::Resume { .. } => w.seen.queues[0].state = 0,
                Act::Online { .. } => w.seen.queues[0].offline = false,
                Act::Create {
                    queue,
                    port,
                    driver,
                } => w.seen.queues.push(Queue {
                    name: queue.clone(),
                    port: port.clone(),
                    driver: driver.clone(),
                    ..Queue::default()
                }),
                Act::Remove { queue } => w.seen.queues.retain(|q| q.name != *queue),
                Act::Legacy { value, .. } => {
                    if let Some(user) = &mut w.seen.user {
                        user.legacy = *value;
                    }
                }
                Act::Power { device, sleeps } => {
                    for d in w.seen.devices.iter_mut().filter(|d| d.id == *device) {
                        d.sleeps = Some(*sleeps);
                    }
                }
                Act::Address { queue, host } => {
                    w.seen.nets.push(Net {
                        port: format!("IP_{host}"),
                        host: host.clone(),
                    });
                    for q in w.seen.queues.iter_mut().filter(|q| q.name == *queue) {
                        q.port = format!("IP_{host}");
                    }
                }
                Act::Enable { device } | Act::Restart { device } => {
                    for d in w.seen.devices.iter_mut().filter(|d| d.id == *device) {
                        d.problem = 0;
                    }
                }
            }
            Ok(())
        }
        fn raw(&mut self, _: &str, bytes: &[u8]) -> Result<u32, String> {
            let mut w = self.0.borrow_mut();
            w.printed = bytes.to_vec();
            if w.jammed {
                w.seen.queues[0].jobs.push(RawJob {
                    id: 55,
                    mask: 0,
                    minutes: 0,
                });
            }
            Ok(55)
        }
        fn answers(&self, host: &str) -> bool {
            host == "192.168.0.77"
        }
        fn breath(&self) -> Duration {
            Duration::ZERO
        }
    }

    fn desk(name: &str, seen: Seen) -> (Desk, Rc<RefCell<Windows>>) {
        let windows = Rc::new(RefCell::new(Windows {
            seen,
            ..Windows::default()
        }));
        let memory = std::env::temp_dir().join(format!("ao-lado-impressora-{name}.json"));
        std::fs::remove_file(&memory).ok();
        (Desk::new(Box::new(Fake(windows.clone())), memory), windows)
    }
    fn order(action: &str, target: &str) -> Order {
        Order {
            action: action.into(),
            target: printer_id(target),
            ..Order::default()
        }
    }

    #[test]
    fn troca_a_entrada_confere_e_sabe_voltar() {
        let (mut desk, windows) = desk(
            "troca",
            seen(
                vec![queue("ELGIN i9", "USB001")],
                vec![device(I9_MOVED, "USB")],
                vec![port("USB001", I9), port("USB003", I9_MOVED)],
            ),
        );
        let point = |to: &str| Order {
            port: to.into(),
            ..order("port", "ELGIN i9")
        };
        // Entrada sem impressora, COM e coisa estranha não passam.
        for wrong in ["USB009", "COM3", "USB", "USB003; calc", "FILE:"] {
            assert!(desk.fix(&point(wrong)).is_err(), "{wrong}");
        }
        assert!(windows.borrow().acts.is_empty());
        assert_eq!(
            desk.fix(&point("USB003")).unwrap(),
            "Troquei a ELGIN i9 da USB001 para a USB003"
        );
        let look = desk.look().unwrap();
        assert_eq!(look.printers[0].aim, Aim::Live);
        assert_eq!(look.printers[0].before.as_deref(), Some("USB001"));
        // A de antes vale mesmo sem impressora nela: é desfazer.
        desk.fix(&point("USB001")).unwrap();
        assert_eq!(windows.borrow().seen.queues[0].port, "USB001");
        // O Windows diz que sim e não troca: não se diz que trocou.
        windows.borrow_mut().stubborn = true;
        assert!(desk.fix(&point("USB003")).is_err());
    }

    #[test]
    fn conserta_so_o_que_foi_pedido_e_ainda_vale() {
        let mut q = queue("ELGIN i9", "USB001");
        q.offline = true;
        q.state = 1;
        q.jobs = vec![
            RawJob {
                id: 7,
                mask: 2,
                minutes: 9,
            },
            RawJob {
                id: 8,
                mask: 0,
                minutes: 0,
            },
        ];
        let mut jammed = device(I9, "ELGIN i9");
        jammed.problem = 43;
        let mut cable = device(r"USB\VID_067B&PID_2303\5", "Prolific");
        cable.service = "Ser2pl".into();
        cable.problem = 10;
        let mut case = seen(vec![q], vec![jammed, cable], vec![]);
        case.spooler = "Stopped".into();
        let (mut desk, windows) = desk("conserta", case);
        desk.fix(&order("spooler", "")).unwrap();
        desk.fix(&order("resume", "ELGIN i9")).unwrap();
        desk.fix(&order("online", "ELGIN i9")).unwrap();
        let job = Order {
            job: 7,
            ..order("job", "ELGIN i9")
        };
        desk.fix(&job).unwrap();
        // De novo: já saiu, e não apaga outra no lugar.
        desk.fix(&job).unwrap();
        desk.fix(&order("device", I9)).unwrap();
        assert!(desk
            .fix(&order("device", r"USB\VID_067B&PID_2303\5"))
            .is_err());
        assert!(desk.fix(&order("resume", "Outra")).is_err());
        assert!(desk.fix(&order("formatar", "ELGIN i9")).is_err());
        let w = windows.borrow();
        assert_eq!(w.seen.queues[0].jobs.len(), 1);
        assert_eq!(w.acts.len(), 5, "{:?}", w.acts);
    }

    #[test]
    fn o_teste_sai_sem_acento_nem_comando_de_gaveta_e_nao_fica_preso() {
        let (mut desk, windows) = desk("teste", seen(vec![queue("i9", "USB001")], vec![], vec![]));
        let id = printer_id("i9");
        assert!(desk.test(&id, "042", "01/01/2027 15:30").is_ok());
        let printed = windows.borrow().printed.clone();
        let text = String::from_utf8(printed.clone()).unwrap();
        assert!(text.contains("NAO E DOCUMENTO FISCAL") && text.contains("0 4 2"));
        assert!(printed.is_ascii());
        // ESC @ e mais nenhum comando: a gaveta abre com ESC p, e o corte é GS V.
        assert_eq!(printed.iter().filter(|b| **b == 0x1b).count(), 1);
        assert!(!printed.iter().any(|b| matches!(b, 0x1d | 0x10 | 0x07)));
        for (code, when) in [("42", "1"), ("0\x1bp", "1"), ("042", "\x1bp0")] {
            assert!(desk.test(&id, code, when).is_err());
        }
        windows.borrow_mut().jammed = true;
        assert!(desk
            .test(&id, "042", "15:30")
            .unwrap_err()
            .contains("preso"));
        assert!(windows.borrow().seen.queues[0].jobs.is_empty());
    }

    #[test]
    fn a_original_toma_a_entrada_da_copia() {
        for mark in ["(Cópia 1)", "(Copiar 1)", "(Copy 2)"] {
            let copy = format!("ELGIN i9 {mark}");
            let case = seen(
                vec![queue("ELGIN i9", "USB001"), queue(&copy, "USB003")],
                vec![device(r"USBPRINT\ELGINI9\7&2A&0&USB003", "ELGIN i9")],
                vec![],
            );
            let look = report(&case, &Memory::default());
            assert_eq!(look.printers[0].aim, moved("USB003"), "{mark}");
            assert_eq!(look.printers[1].copy_of.as_deref(), Some("ELGIN i9"));
        }
        // Duas iguais ligadas de verdade: caixa e cozinha. A pessoa escolhe.
        let case = seen(
            vec![
                queue("ELGIN i9", "USB001"),
                queue("ELGIN i9 (Cópia 1)", "USB003"),
            ],
            vec![
                device(r"USBPRINT\ELGINI9\7&2A&0&USB003", "ELGIN i9"),
                device(r"USBPRINT\ELGINI9\7&2B&0&USB004", "ELGIN i9"),
            ],
            vec![],
        );
        assert_eq!(aims(&case)[0], Aim::Choose);
        // Nome com parênteses que não é cópia, e cópia de outra coisa.
        for name in ["ELGIN i9(USB)", "HP (Cópia 1)", "ELGIN i9 (Copiadora)"] {
            let case = seen(
                vec![queue("ELGIN i9", "USB001"), queue(name, "USB003")],
                vec![],
                vec![],
            );
            assert_eq!(
                report(&case, &Memory::default()).printers[1].copy_of,
                None,
                "{name}"
            );
        }
    }

    #[test]
    fn refaz_a_que_sumiu_com_o_mesmo_nome_e_desfaz() {
        let mut first = queue("ELGIN i9", "USB003");
        first.driver = "ELGIN i9 Driver".into();
        let mut case = seen(
            vec![first],
            vec![device(r"USBPRINT\ELGINI9\7&2A&0&USB003", "ELGIN i9")],
            vec![],
        );
        case.drivers = vec!["ELGIN i9 Driver".into()];
        let (mut desk, windows) = desk("sumiu", case);
        desk.remember();
        windows.borrow_mut().seen.queues.clear();
        let look = desk.look().unwrap();
        assert_eq!(look.missing[0].name, "ELGIN i9");
        assert_eq!(look.missing[0].to.as_deref(), Some("USB003"));
        desk.fix(&order("create", "ELGIN i9")).unwrap();
        let look = desk.look().unwrap();
        assert!(look.missing.is_empty() && look.printers[0].created);
        assert_eq!(look.printers[0].driver, "ELGIN i9 Driver");
        desk.fix(&order("remove", "ELGIN i9")).unwrap();
        assert!(windows.borrow().seen.queues.is_empty());
        assert!(desk.look().unwrap().missing.is_empty());
    }

    #[test]
    fn nao_inventa_impressora_nem_tira_a_dos_outros() {
        let mut q = queue("ELGIN i9", "USB003");
        q.driver = "Driver".into();
        let here = || device(r"USBPRINT\ELGINI9\7&2A&0&USB003", "ELGIN i9");
        let (mut desk, windows) = desk("inventa", seen(vec![q], vec![here()], vec![]));
        desk.remember();
        assert!(desk.fix(&order("remove", "ELGIN i9")).is_err());
        assert!(desk.fix(&order("create", "Nunca vista")).is_err());
        // Sem o driver, e sem a impressora ligada, não se cria nada.
        windows.borrow_mut().seen.queues.clear();
        assert!(desk.fix(&order("create", "ELGIN i9")).is_err());
        windows.borrow_mut().seen.drivers = vec!["Driver".into()];
        windows.borrow_mut().seen.devices.clear();
        assert!(desk.fix(&order("create", "ELGIN i9")).is_err());
        assert!(windows.borrow().acts.is_empty());
        // Sumiu há mais de um mês: foi alguém que tirou.
        let mut memory = Memory::default();
        memory.good.insert(
            "Velha".into(),
            Good {
                driver: "x".into(),
                port: "USB001".into(),
                paper: String::new(),
                at: 1,
            },
        );
        memory.learn(&Seen::default(), now());
        assert!(memory.good.is_empty());
    }

    #[test]
    fn padrao_e_energia_guardam_o_que_era() {
        let mut printer = device(I9, "ELGIN i9");
        printer.sleeps = Some(true);
        let mut case = seen(vec![], vec![printer], vec![]);
        case.user = Some(User {
            sid: "S-1-5-21-1-2-3-1001".into(),
            legacy: -1,
            printer: "HP".into(),
        });
        let (mut desk, windows) = desk("padrao", case);
        let on = |action: &str, target: &str, on| Order {
            on,
            ..order(action, target)
        };
        // Desfazer sem ter feito não inventa valor.
        assert!(desk.fix(&on("default", "", false)).is_err());
        assert!(desk.fix(&on("power", I9, true)).is_err());
        desk.fix(&on("default", "", true)).unwrap();
        desk.fix(&on("default", "", true)).unwrap();
        desk.fix(&on("power", I9, false)).unwrap();
        let look = desk.look().unwrap();
        let default = look.default.unwrap();
        assert!(!default.wanders && default.ours && default.name == "HP");
        assert!(!look.naps[0].sleeps && look.naps[0].ours);
        desk.fix(&on("default", "", false)).unwrap();
        desk.fix(&on("power", I9, true)).unwrap();
        let w = windows.borrow();
        assert_eq!(w.seen.user.as_ref().unwrap().legacy, -1);
        assert_eq!(w.seen.devices[0].sleeps, Some(true));
        assert_eq!(w.acts.len(), 4);
        assert!(!is_person("S-1-5-18") && !is_person("S-1-5-21-1'; calc"));
    }

    #[test]
    fn so_troca_para_endereco_que_atende_na_rede_de_dentro() {
        let mut case = seen(vec![queue("Cozinha", "IP_192.168.0.20")], vec![], vec![]);
        case.nets = vec![Net {
            port: "IP_192.168.0.20".into(),
            host: "192.168.0.20".into(),
        }];
        let (mut desk, windows) = desk("rede", case);
        let net = desk.look().unwrap().printers.remove(0).net.unwrap();
        assert!(!net.answers && net.host == "192.168.0.20");
        let to = |host: &str| Order {
            host: host.into(),
            ..order("address", "Cozinha")
        };
        for wrong in [
            "8.8.8.8",
            "127.0.0.1",
            "192.168.0.255",
            "192.168.0",
            "x",
            "192.168.0.21",
        ] {
            assert!(desk.fix(&to(wrong)).is_err(), "{wrong}");
        }
        assert!(windows.borrow().acts.is_empty());
        desk.fix(&to("192.168.0.77")).unwrap();
        let printer = desk.look().unwrap().printers.remove(0);
        assert!(printer.net.unwrap().answers);
        assert_eq!(printer.before.as_deref(), Some("IP_192.168.0.20"));
        desk.fix(&order("back", "Cozinha")).unwrap();
        assert_eq!(windows.borrow().seen.queues[0].port, "IP_192.168.0.20");
    }

    #[test]
    fn avisa_o_windows_com_defeito_e_o_papel_curto() {
        for (build, ubr, bad) in [
            (26100, 9168, true),
            (26200, 9710, true),
            (26200, 9711, false),
            (26100, 9167, false),
            (26300, 9000, true),
            (26300, 9711, false),
            (19045, 9300, false),
        ] {
            assert_eq!(flawed_windows(build, ubr), bad, "{build}.{ubr}");
        }
        let mut q = queue("MP-4200", "USB001");
        q.paper = "A4".into();
        q.papers = vec!["A4".into(), "Print width 80mm".into()];
        assert_eq!(short_paper(&q).unwrap().roll, "Print width 80mm");
        q.paper = "Print width 80mm".into();
        assert_eq!(short_paper(&q), None);
        // Impressora de escritório em A4 está certa.
        q.paper = "A4".into();
        q.papers = vec!["A4".into(), "Carta".into(), "A5".into()];
        assert_eq!(short_paper(&q), None);
    }

    #[test]
    fn nome_de_impressora_nao_vira_comando() {
        let name = "x'; Remove-Item C:\\ -Recurse; '";
        for act in [
            Act::Point {
                queue: name.into(),
                port: "USB003".into(),
            },
            Act::Resume { queue: name.into() },
            Act::Drop {
                queue: name.into(),
                job: 3,
            },
            Act::Restart {
                device: name.into(),
            },
        ] {
            assert!(!act_script(&act).contains("Remove-Item"));
        }
    }

    /// Para rodar num PowerShell de verdade: `AO_LADO_PS=pasta cargo test escreve_os_scripts`.
    #[test]
    fn escreve_os_scripts() {
        let Ok(folder) = std::env::var("AO_LADO_PS") else {
            return;
        };
        let evil = "Caixa 'ç'; New-Item /tmp/INVADIU; $(New-Item /tmp/INVADIU) `\"";
        let save = |name: &str, text: String| {
            std::fs::write(Path::new(&folder).join(name), text).unwrap();
        };
        save("look.ps1", look_script());
        let q = || evil.to_owned();
        for (name, act) in [
            ("start.ps1", Act::StartSpooler),
            ("restart.ps1", Act::RestartSpooler),
            (
                "point.ps1",
                Act::Point {
                    queue: q(),
                    port: "USB003".into(),
                },
            ),
            ("resume.ps1", Act::Resume { queue: q() }),
            ("online.ps1", Act::Online { queue: q() }),
            (
                "drop.ps1",
                Act::Drop {
                    queue: q(),
                    job: 12,
                },
            ),
            ("enable.ps1", Act::Enable { device: q() }),
            (
                "create.ps1",
                Act::Create {
                    queue: q(),
                    driver: q(),
                    port: "USB003".into(),
                },
            ),
            ("remove.ps1", Act::Remove { queue: q() }),
            (
                "legacy.ps1",
                Act::Legacy {
                    sid: "S-1-5-21-7-1001".into(),
                    value: 1,
                },
            ),
            (
                "legacy-back.ps1",
                Act::Legacy {
                    sid: "S-1-5-21-7-1001".into(),
                    value: -1,
                },
            ),
            (
                "power.ps1",
                Act::Power {
                    device: r"USB\VID_20D1&PID_7008\7&9&0&2".into(),
                    sleeps: false,
                },
            ),
            (
                "address.ps1",
                Act::Address {
                    queue: q(),
                    host: "192.168.0.77".into(),
                },
            ),
            ("device.ps1", Act::Restart { device: q() }),
            (
                "missing.ps1",
                Act::Point {
                    queue: "Nenhuma".into(),
                    port: "USB003".into(),
                },
            ),
        ] {
            save(name, act_script(&act));
        }
    }
}
