//! O que este computador conta de si, e as ordens que cumpre, sem ninguém abrir a tela.
//!
//! Medir custa: o uso só sai daqui enquanto a API disser que alguém está olhando.

use crate::{
    activity::Sign,
    automation_log::{self, Ask, Clock, Limits},
    bell::Bell,
    boot::{self, Boots},
    brand::{Brand, Shelf},
    clock::{Watchmaker, SLOW, TOLERATED},
    copies,
    database::Script,
    device::{self, Enrollment, Registration},
    door::Opening,
    evidence::{self, Witness},
    files, hub_cards,
    network::{self, Inspector},
    prepare, printer,
    protocol::{device_request, Transport},
    repair,
    station::{Orders, Report, Station, Watcher},
    tune::{self, Tuner},
    update::{Installer, Offer, Updates},
    weekly::{self, Busy, Restarter, Weekly, CALM},
    zone::{self, Attempt, Expected, Hour, Verdict},
};
use ring::digest;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

const IDLE: Duration = Duration::from_secs(10);
const WATCHED: Duration = Duration::from_secs(2);
/// Alguém está com o banco aberto, consulta atrás de consulta.
const FAST: Duration = Duration::from_secs(1);
/// Rede fora: não insiste na mesma cadência de quem está respondendo.
const RETRY: Duration = Duration::from_secs(30);
/// Sem falar com a API por tanto tempo, a culpa pode ser da data errada.
const LOST: Duration = Duration::from_secs(10 * 60);
const ASK_TIME_EVERY: Duration = Duration::from_secs(60 * 60);
/// Ordem emendada em ordem não prende o vigia além disto.
const ERRANDS: Duration = IDLE;
/// Resposta pronta há mais que isto não espera as outras ordens da mesma leva.
const SOON: Duration = Duration::from_millis(300);
const DETAILS_EVERY: Duration = Duration::from_secs(10 * 60);
const MAX_PROGRAMS: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub name: String,
    pub label: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub system: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub system: String,
    pub processor: String,
    pub cores: usize,
    pub memory_bytes: u64,
    pub graphics: Option<String>,
    pub model: Option<String>,
    pub hostname: String,
    pub user: Option<String>,
    /// ISO 8601, em UTC.
    pub booted_at: Option<String>,
    pub addresses: Vec<String>,
    pub app_version: String,
    pub disks: Vec<Disk>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub windows: Option<WindowsBuild>,
}

/// `26200.9711`. O servidor é que sabe o que cada uma tem de errado.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WindowsBuild {
    pub build: u32,
    pub revision: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub processor: f32,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    pub disk_bytes_per_second: u64,
    pub received_bytes_per_second: u64,
    pub sent_bytes_per_second: u64,
    pub programs: Vec<Program>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub key: String,
    pub name: String,
    pub file: String,
    pub count: usize,
    pub processor: f32,
    pub memory_bytes: u64,
    pub disk_bytes_per_second: u64,
    pub protected: bool,
}

/// Um processo como o sistema conta.
#[derive(Debug, Clone, PartialEq)]
pub struct Process {
    pub pid: u32,
    /// Vazio quando o sistema não deixa ver de quem é.
    pub path: String,
    pub file: String,
    /// O nome que o fabricante deu ao programa.
    pub title: Option<String>,
    /// De 0 a 100, já dividido pelos núcleos.
    pub processor: f32,
    pub memory_bytes: u64,
    pub disk_bytes_per_second: u64,
}

/// O apelido que viaja no lugar do caminho: o caminho traz o nome da pessoa.
pub fn program_key(process: &Process) -> String {
    let source = if process.path.is_empty() {
        &process.file
    } else {
        &process.path
    };
    let hash = digest::digest(&digest::SHA256, source.to_lowercase().as_bytes());
    let mut short = [0; 8];
    short.copy_from_slice(&hash.as_ref()[..8]);
    format!("{:016x}", u64::from_be_bytes(short))
}

/// Encerrar derrubaria o computador, o antivírus ou o próprio Ao Lado. Na dúvida, protege.
pub fn is_protected(process: &Process, own_path: &str) -> bool {
    let path = process.path.to_lowercase().replace('/', "\\");
    if path.is_empty() || (!own_path.is_empty() && process.path.eq_ignore_ascii_case(own_path)) {
        return true;
    }
    const PLACES: [&str; 8] = [
        ":\\windows\\",
        "\\windows defender",
        "\\windowsapps\\microsoftwindows.",
        "\\aolado\\",
        // Linux, com as barras já viradas.
        "\\usr\\lib\\systemd\\",
        "\\usr\\libexec\\",
        "\\usr\\sbin\\",
        "\\usr\\lib\\xorg\\",
    ];
    const FILES: [&str; 6] = [
        "systemd",
        "gnome-shell",
        "xwayland",
        "dbus-daemon",
        "aolado.exe",
        "aolado",
    ];
    PLACES.iter().any(|p| path.contains(p)) || FILES.contains(&process.file.to_lowercase().as_str())
}

/// Junta os processos do mesmo programa: ninguém quer ver 14 linhas do Chrome.
pub fn programs(processes: &[Process], own_path: &str) -> Vec<Program> {
    let mut found: HashMap<String, Program> = HashMap::new();
    for process in processes {
        let key = program_key(process);
        let program = found.entry(key.clone()).or_insert_with(|| Program {
            key,
            name: display_name(process),
            file: process.file.clone(),
            count: 0,
            processor: 0.0,
            memory_bytes: 0,
            disk_bytes_per_second: 0,
            protected: is_protected(process, own_path),
        });
        program.count += 1;
        program.processor = (program.processor + process.processor.max(0.0)).min(100.0);
        program.memory_bytes += process.memory_bytes;
        program.disk_bytes_per_second += process.disk_bytes_per_second;
    }
    let mut programs: Vec<_> = found.into_values().collect();
    // Cabem os que mais pesam, em processador ou em memória: a tela ordena pelos dois.
    programs.sort_by_key(|p| std::cmp::Reverse(p.memory_bytes));
    let mut rest = programs.split_off(programs.len().min(MAX_PROGRAMS / 2));
    rest.sort_by(|a, b| b.processor.total_cmp(&a.processor));
    programs.extend(rest.into_iter().take(MAX_PROGRAMS / 2));
    programs.sort_by(|a, b| b.processor.total_cmp(&a.processor));
    programs
}

fn display_name(process: &Process) -> String {
    let title = process.title.as_deref().unwrap_or("").trim();
    if !title.is_empty() {
        return title.to_owned();
    }
    let stem = process.file.strip_suffix(".exe").unwrap_or(&process.file);
    let mut letters = stem.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => "Sem nome".to_owned(),
    }
}

/// O sistema por baixo. Quem mede e quem encerra de verdade.
pub trait Machine {
    fn details(&mut self) -> Details;
    fn usage(&mut self) -> Usage;
    /// `Err` leva a frase que a pessoa vai ler.
    fn end_program(&mut self, key: &str) -> Result<(), String>;
    /// A hora deste computador, em milissegundos.
    fn time(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64)
    }
    /// Quantos segundos somar à hora de Greenwich para ter a daqui.
    fn utc_offset(&self) -> i64 {
        -3 * 60 * 60
    }
    /// O nome do fuso no Windows.
    fn zone(&self) -> String {
        String::new()
    }
    /// O Windows acerta a hora pela internet. `None`: não se sabe.
    fn is_automatic(&self) -> Option<bool> {
        None
    }
    /// Anda com o relógio: negativo atrasa.
    fn move_clock(&mut self, milliseconds: i64) -> Result<(), String>;
    /// Pede a hora ao servidor de hora do Windows. Para quando nem a API responde: com a data
    /// muito errada, a conexão segura é recusada.
    fn ask_time(&mut self);
}

/// O relógio foi acertado, ou não deu.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClockFix {
    /// Quanto estava adiantado. Negativo: atrasado.
    ahead_seconds: i64,
    ok: bool,
    message: String,
}

/// O fuso foi acertado, ou a hora automática religada, sem ninguém pedir. Ou não deu.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ZoneFix {
    from: i32,
    to: i32,
    /// Foi a hora automática, e não o fuso.
    automatic: bool,
    ok: bool,
    message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    command_id: String,
    ok: bool,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
}

#[derive(Serialize, Default)]
struct Sync<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<Details>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<Usage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    station: Option<Report>,
    /// O número desta versão. Quem não manda não sabe se atualizar.
    #[serde(skip_serializing_if = "Option::is_none")]
    build: Option<u64>,
    #[serde(rename = "updateError", skip_serializing_if = "Option::is_none")]
    update_error: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clock: Option<&'a ClockFix>,
    #[serde(skip_serializing_if = "Option::is_none")]
    zone: Option<&'a ZoneFix>,
    /// Como está a hora agora. Vai em toda volta, e só depois de se ter certeza.
    #[serde(skip_serializing_if = "Option::is_none")]
    hour: Option<&'static str>,
    /// A versão da marca que já está aqui.
    #[serde(skip_serializing_if = "Option::is_none")]
    brand: Option<String>,
    /// Só quando se olhou a rede de novo.
    #[serde(skip_serializing_if = "Option::is_none")]
    network: Option<network::Report>,
    /// Vai com o retrato, e quando se descobre por que tinha desligado.
    #[serde(skip_serializing_if = "Option::is_none")]
    boot: Option<boot::Report>,
    /// As vezes que ligou antes de o Ao Lado contar. Só quando a API pede.
    #[serde(skip_serializing_if = "Option::is_none")]
    past: Option<Vec<boot::Past>>,
    results: &'a [Outcome],
    /// O banco que se abriu sem senha, e se já fechou.
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    doors: Vec<Opening>,
    /// Lê a resposta: a próxima ordem pode vir nela. API antiga não conhece, e não manda.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    takes: bool,
}

#[derive(Deserialize)]
struct Answer {
    watched: bool,
    #[serde(default)]
    fast: bool,
    commands: Vec<Command>,
    #[serde(default)]
    station: Option<Orders>,
    #[serde(default)]
    update: Option<Offer>,
    /// A hora da API, em milissegundos.
    #[serde(default)]
    now: Option<i64>,
    /// O fuso do posto. API antiga não manda, e aí só se cuida da hora.
    #[serde(default)]
    zone: Option<Expected>,
    #[serde(default)]
    brand: Option<Brand>,
    /// Ela ainda não tem o passado deste computador. API antiga não pede.
    #[serde(default)]
    past: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Command {
    id: String,
    kind: String,
    #[serde(default)]
    program_key: String,
    #[serde(default)]
    part: String,
    #[serde(default)]
    sql: String,
    #[serde(default)]
    user: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    database: String,
    #[serde(default)]
    rows: bool,
    /// Uma pessoa pediu, e sem senha o banco pode ser aberto só para isto.
    #[serde(default)]
    opens: bool,
    /// Ninguém pediu: nunca abre, diga o que disser a linha de cima.
    #[serde(default)]
    auto: bool,
    #[serde(default)]
    step: String,
    #[serde(default)]
    fix: bool,
    #[serde(default)]
    server: String,
    /// Parar o webPosto enquanto o script roda.
    #[serde(default)]
    pause: bool,
    #[serde(default)]
    path: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    stamp: String,
    /// O que limpar.
    #[serde(default)]
    keys: Vec<String>,
    /// O item que liga junto com o Windows.
    #[serde(default)]
    starter: String,
    #[serde(default)]
    on: bool,
    /// O banco relê o arquivo depois de gravado.
    #[serde(default)]
    apply: bool,
    #[serde(default)]
    printer: printer::Order,
    /// O que conferir num computador novo.
    #[serde(default)]
    prepare: prepare::Order,
    #[serde(default)]
    repair: repair::Order,
    /// O número que sai no papel de teste, e a hora de lá.
    #[serde(default)]
    code: String,
    #[serde(default)]
    when: String,
    /// Na investigação, olhar os discos também.
    #[serde(default)]
    drives: bool,
    /// O dia e o bico para comparar com a automação.
    #[serde(default)]
    day: String,
    #[serde(default)]
    pump: String,
}

impl Command {
    /// Uma pessoa pediu como `postgres` e não sabe a senha. Ordem sem pessoa nunca abre nada.
    fn may_open(&self) -> bool {
        self.opens && !self.auto && self.user == "postgres" && self.password.is_empty()
    }
}

/// O registro da automação, ou a procura de cópias, na linha dela: leva até um minuto, e o vigia não
/// espera.
struct Reading {
    command_id: String,
    stop: Arc<AtomicBool>,
    answer: Receiver<Result<String, String>>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

const PRINTERS_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const ONLY_WINDOWS: &str = "Isto só funciona no Windows.";

pub struct Maintenance<M> {
    path: PathBuf,
    machine: M,
    next: Option<Instant>,
    bell: Bell,
    /// A última volta inteira não chegou à API.
    lost: bool,
    details_at: Option<Instant>,
    watched: bool,
    fast: bool,
    results: Vec<Outcome>,
    computer_id: String,
    watcher: Option<Watcher<Box<dyn Station>>>,
    updates: Option<Updates>,
    tuner: Option<Box<dyn Tuner>>,
    printers: Option<printer::Desk>,
    surveyor: Option<Box<dyn prepare::Surveyor>>,
    bench: Option<repair::Bench>,
    /// Quando se anotou a última configuração boa das impressoras.
    printers_at: Option<Instant>,
    brand: Option<Shelf>,
    network: Option<Inspector>,
    boots: Option<Boots>,
    watchmaker: Watchmaker,
    clock: Option<ClockFix>,
    zone: Option<ZoneFix>,
    hour: Option<Hour>,
    /// O que se viu do fuso na volta passada.
    seen: Option<Verdict>,
    /// A hora de Greenwich está errada e a da parede pode estar certa: não se mexe nela.
    holding: bool,
    zone_try: Attempt,
    automatic_try: Attempt,
    /// Desde quando a API não responde.
    silent_since: Option<Instant>,
    reading: Option<Reading>,
    shelves: Option<Arc<dyn copies::Shelves>>,
    search: Option<Reading>,
    witness: Option<Arc<dyn Witness>>,
    inquiry: Option<Reading>,
    weekly: Weekly,
    /// A hora da API na última conversa, e quando foi.
    server_time: Option<(i64, Instant)>,
}

impl<M: Machine> Maintenance<M> {
    pub fn new(path: PathBuf, machine: M) -> Self {
        Self {
            path,
            machine,
            next: None,
            bell: Bell::default(),
            lost: false,
            details_at: None,
            watched: false,
            fast: false,
            results: vec![],
            computer_id: String::new(),
            watcher: None,
            updates: None,
            tuner: None,
            printers: None,
            surveyor: None,
            bench: None,
            printers_at: None,
            brand: None,
            network: None,
            boots: None,
            watchmaker: Watchmaker::default(),
            clock: None,
            zone: None,
            hour: None,
            seen: None,
            holding: false,
            zone_try: Attempt::default(),
            automatic_try: Attempt::default(),
            silent_since: None,
            reading: None,
            shelves: None,
            search: None,
            witness: None,
            inquiry: None,
            weekly: Weekly::default(),
            server_time: None,
        }
    }

    /// Quem toca: a espera por ordem, e as leituras que rodam à parte quando terminam.
    pub fn called_by(mut self, bell: Bell) -> Self {
        self.bell = bell;
        self
    }

    /// Posto com webPosto: o vigia dá uma volta junto com cada conversa com a API.
    pub fn watching(mut self, station: Box<dyn Station>) -> Self {
        let place = self.path.with_file_name("banco-aberto.json");
        self.watcher = Some(Watcher::new(station).keeping_ticket(place));
        self
    }

    /// Programa com janela para mostrar a marca da empresa.
    pub fn branded(mut self, path: PathBuf) -> Self {
        self.brand = Some(Shelf::new(path));
        self
    }

    /// Sistema em que se sabe o que há com a rede.
    pub fn inspecting(mut self, wire: Arc<dyn network::Wire>) -> Self {
        self.network = Some(Inspector::new(wire));
        self
    }

    /// Sistema que guarda por que desligou.
    pub fn explaining(mut self, log: Arc<dyn boot::BootLog>) -> Self {
        self.boots = Some(Boots::new(log));
        self
    }

    /// Sistema em que dá para limpar e escolher o que liga junto.
    pub fn printing(mut self, printers: Box<dyn printer::Printers>) -> Self {
        // A entrada de antes de cada conserto fica junto do registro deste computador.
        let memory = self.path.with_file_name("impressoras.json");
        self.printers = Some(printer::Desk::new(printers, memory));
        self
    }

    /// Sistema em que se sabe onde procurar cópia do banco.
    pub fn keeping(mut self, shelves: Arc<dyn copies::Shelves>) -> Self {
        self.shelves = Some(shelves);
        self
    }

    /// Sistema que guarda o que aconteceu com ele.
    pub fn witnessing(mut self, witness: Arc<dyn Witness>) -> Self {
        self.witness = Some(witness);
        self
    }

    /// Sistema que se reinicia sem ninguém na frente.
    pub fn restarting(mut self, system: Arc<dyn Restarter>) -> Self {
        self.weekly = Weekly::new(system);
        self
    }

    /// Sistema em que se instala o webPosto.
    pub fn surveying(mut self, surveyor: Box<dyn prepare::Surveyor>) -> Self {
        self.surveyor = Some(surveyor);
        self
    }

    /// Sistema em que se conserta o que a conferência achou.
    pub fn repairing(mut self, fixer: Box<dyn repair::Fixer>) -> Self {
        let memory = self.path.with_file_name("consertos.json");
        self.bench = Some(repair::Bench::new(fixer, memory));
        self
    }

    pub fn tuning(mut self, tuner: Box<dyn Tuner>) -> Self {
        self.tuner = Some(tuner);
        self
    }

    /// Programa que sabe se trocar por uma versão mais nova.
    pub fn updating(mut self, installer: Box<dyn Installer>) -> Self {
        self.updates = Some(Updates::new(installer));
        self
    }

    /// Chame a cada segundo, e na hora em que a campainha tocar, numa linha só para isto: medir e esperar
    /// a rede demoram.
    pub fn tick(&mut self, transport: &impl Transport, now: Instant) {
        // Antes de tudo: não depende de rede, nem de este computador ainda estar registrado.
        if let Some(watcher) = &mut self.watcher {
            watcher.watch_doors(now, &|| self.machine.time());
        }
        let called = self.bell.hear();
        let useful = self.turn(transport, now, called);
        if called {
            self.bell.serve(useful);
        }
    }

    /// Devolve se houve ordem ou resposta.
    fn turn(&mut self, transport: &impl Transport, now: Instant, called: bool) -> bool {
        let due = self.next.map_or(true, |at| now >= at);
        if !due && !called {
            return false;
        }
        let Enrollment::Registered(registration) = device::load(&self.path) else {
            return false;
        };
        if self.computer_id != registration.computer_id {
            // Outro registro: o retrato e as respostas eram do anterior.
            self.computer_id = registration.computer_id.clone();
            self.details_at = None;
            self.results.clear();
            self.reading = None;
            self.search = None;
            self.inquiry = None;
            self.server_time = None;
        } else if !due {
            // Só a ordem: a volta do vigia continua na hora dela.
            self.collect_reading();
            let heard = self.errands(transport, &registration, vec![], now);
            if heard.is_some() && self.lost {
                // A rede voltou: o resto não espera o fim da folga.
                self.next = Some(now);
            }
            return heard.unwrap_or(false);
        }
        let heard = self.sync(transport, &registration, now);
        let wait = match heard {
            Some(_) if self.fast => FAST,
            Some(_) if self.watched => WATCHED,
            Some(_) if self.watcher.as_ref().is_some_and(Watcher::is_followed) => WATCHED,
            Some(_) => IDLE,
            None => RETRY,
        };
        self.lost = heard.is_none();
        if self.lost && self.watcher.is_some() {
            let since = *self.silent_since.get_or_insert(now);
            if now.duration_since(since) >= LOST {
                if !self.holding {
                    self.machine.ask_time();
                }
                self.silent_since = Some(now + ASK_TIME_EVERY);
            }
        } else {
            self.silent_since = None;
        }
        self.next = Some(now + wait);
        heard.unwrap_or(false)
    }

    /// Uma volta inteira: o vigia, o retrato e as ordens. `None` = não deu para falar com a API; senão, se
    /// houve ordem ou resposta.
    fn sync(
        &mut self,
        transport: &impl Transport,
        registration: &Registration,
        now: Instant,
    ) -> Option<bool> {
        let fresh = self
            .details_at
            .is_some_and(|at| now.duration_since(at) < DETAILS_EVERY);
        let due = !fresh;
        self.collect_reading();
        // Antes do reinício da semana: uma venda de agora há pouco ainda o impede.
        let station = self.watcher.as_mut().and_then(|w| w.look(now));
        self.turn_weekly(now);
        if let Some(network) = &mut self.network {
            network.turn(now);
        }
        if let Some(boots) = &mut self.boots {
            boots.turn(now, self.machine.time());
        }
        let body = Sync {
            details: due.then(|| self.machine.details()),
            usage: self.watched.then(|| self.machine.usage()),
            station,
            build: self.updates.as_ref().and_then(Updates::build),
            update_error: self.updates.as_ref().and_then(Updates::error),
            clock: self.clock.as_ref(),
            zone: self.zone.as_ref(),
            hour: self.hour.map(Hour::name),
            brand: self
                .brand
                .as_mut()
                .map(|shelf| shelf.version(&registration.computer_id)),
            network: self.network.as_ref().and_then(|n| n.report(now)),
            boot: self.boots.as_ref().and_then(|b| b.report(due)),
            past: self
                .boots
                .as_ref()
                .and_then(|b| b.past(self.machine.time())),
            results: &self.results,
            doors: self.watcher.as_ref().map_or(vec![], |w| w.doors().to_vec()),
            takes: false,
        };
        let posto = body.station.is_some();
        let doors = body.doors.len();
        let (local, asked) = (self.machine.time(), Instant::now());
        let Some(answer) = self.ask(transport, registration, &body) else {
            if let Some(watcher) = &mut self.watcher {
                watcher.unheard();
            }
            if let Some(network) = &mut self.network {
                network.unheard(now);
            }
            return None;
        };
        let took = asked.elapsed();
        if let Some(server) = answer.now {
            self.server_time = Some((server, Instant::now()));
        }
        if let Some(network) = &mut self.network {
            network.heard(now);
        }
        if let Some(boots) = &mut self.boots {
            boots.heard();
            if answer.past {
                boots.remember(now);
            }
        }
        self.clock = None;
        self.zone = None;
        if let Some(server) = answer.now.filter(|_| posto) {
            // A hora daqui na volta: a de antes do pedido, mais o que ele levou.
            let local = local + took.as_millis() as i64;
            let server = server + took.as_millis() as i64 / 2;
            self.keep_time(answer.zone, local, server, took, now);
        }
        if let Some((shelf, brand)) = self.brand.as_mut().zip(answer.brand) {
            // Não gravou: a versão continua a antiga, e na próxima volta ela vem de novo.
            shelf.keep(&registration.computer_id, brand).ok();
        }
        if let Some((watcher, orders)) = self.watcher.as_mut().zip(answer.station) {
            watcher.delivered(orders);
            watcher.doors_heard(doors);
        }
        if due {
            self.details_at = Some(now);
        }
        let told = !self.results.is_empty();
        self.results.clear();
        // Só depois de falar com a API: olhar leva segundos, e quem espera vem antes.
        let stale = self
            .printers_at
            .map_or(true, |at| now.duration_since(at) >= PRINTERS_EVERY);
        if let Some(desk) = self.printers.as_mut().filter(|_| stale && !answer.fast) {
            self.printers_at = Some(now);
            desk.remember();
        }
        self.watched = answer.watched;
        self.fast = answer.fast;
        let ordered = !answer.commands.is_empty();
        if ordered {
            self.errands(transport, registration, answer.commands, now);
        }
        // Por último: dando certo, este processo é encerrado.
        let near = self.weekly.is_near(now);
        if let Some((updates, offer)) = self.updates.as_mut().zip(answer.update).filter(|_| !near) {
            let device = format!("Device {}", registration.device_token);
            updates.offered(&registration.api, &device, &offer, now);
        }
        Some(told || ordered)
    }

    /// Cumpre as ordens, conta o que houve, e cumpre as que vierem na resposta. Sem ordem nenhuma, pergunta
    /// por elas. `None` = não deu para falar com a API; senão, se houve ordem ou resposta.
    fn errands(
        &mut self,
        transport: &impl Transport,
        registration: &Registration,
        mut commands: Vec<Command>,
        now: Instant,
    ) -> Option<bool> {
        let began = Instant::now();
        let mut useful = false;
        let mut ask = commands.is_empty();
        loop {
            useful |= !commands.is_empty() || !self.results.is_empty();
            let mut left = commands.len();
            for command in commands {
                left -= 1;
                let started = Instant::now();
                self.obey(command, now + began.elapsed());
                if left > 0 && started.elapsed() > SOON {
                    // A pessoa está esperando esta, e a próxima pode demorar.
                    self.tell(transport, registration, false);
                }
            }
            if self.results.is_empty() && !ask {
                return Some(useful);
            }
            ask = false;
            let takes = began.elapsed() < ERRANDS;
            commands = self.tell(transport, registration, takes)?;
            if commands.is_empty() {
                return Some(useful);
            }
        }
    }

    /// Conta o que está pronto. Não chegou: vai na próxima volta. Devolve as ordens que vieram.
    fn tell(
        &mut self,
        transport: &impl Transport,
        registration: &Registration,
        takes: bool,
    ) -> Option<Vec<Command>> {
        // Medir leva tempo, e quem só busca a ordem tem pressa.
        let measures = self.watched && !self.results.is_empty();
        let body = Sync {
            usage: measures.then(|| self.machine.usage()),
            results: &self.results,
            takes,
            ..Sync::default()
        };
        let answer = self.ask(transport, registration, &body)?;
        self.results.clear();
        Some(answer.commands)
    }

    fn obey(&mut self, command: Command, now: Instant) {
        if self.weekly.is_leaving(now) {
            self.results.push(Outcome {
                command_id: command.id,
                ok: false,
                message: "Este computador está reiniciando. Tente daqui a pouco.".to_owned(),
                output: None,
            });
            return;
        }
        if matches!(
            command.kind.as_str(),
            "read-automation-log" | "copy-look" | "investigate" | "restart-computer"
        ) {
            let id = command.id.clone();
            let started = match command.kind.as_str() {
                "copy-look" => self.start_search(command.id),
                "investigate" => self.start_inquiry(command.id, command.drives),
                "restart-computer" => self.start_weekly(command.id, now),
                _ => self.start_reading(command),
            };
            if let Err(message) = started {
                self.results.push(Outcome {
                    command_id: id,
                    ok: false,
                    message,
                    output: None,
                });
            }
            return;
        }
        // O que se diz quando dá certo.
        let mut good = String::new();
        let done = match command.kind.as_str() {
            "check-pay" | "point-to-server" => match &mut self.watcher {
                Some(watcher) if command.kind == "check-pay" => {
                    watcher.check_pay(&command.step, command.fix)
                }
                Some(watcher) => watcher.point_to_server(&command.server),
                None => Err("Este computador não tem webPosto.".to_owned()),
            }
            .map(|text| {
                good = text;
                None
            }),
            "end-program" => self
                .machine
                .end_program(&command.program_key)
                .map(|()| None),
            "restart-service" => match &mut self.watcher {
                Some(watcher) => watcher.restart(&command.part).map(|()| None),
                None => Err("Este computador não tem webPosto.".to_owned()),
            },
            "close-pdv" => self.close_pdv(now).map(|text| {
                good = text;
                None
            }),
            "run-sql" => match &mut self.watcher {
                Some(watcher) => {
                    let script = Script {
                        sql: &command.sql,
                        user: &command.user,
                        password: &command.password,
                        database: &command.database,
                        rows: command.rows,
                    };
                    if command.may_open() {
                        let clock = || self.machine.time();
                        watcher.run_sql_without_password(
                            &script,
                            command.pause,
                            &command.id,
                            &clock,
                        )
                    } else {
                        watcher.run_sql(&script, command.pause)
                    }
                    .map(Some)
                }
                None => Err("Este computador não tem webPosto.".to_owned()),
            },
            "list-files" | "read-file" | "write-file" => self.file(&command).map(Some),
            "tune-look" | "tune-clean" | "tune-starter" | "tune-shield" => {
                self.tune(&command).map(Some)
            }
            // Sem parâmetro nenhum: quem manda não escolhe o arquivo.
            "read-hub-cards" => hub_cards::look(Path::new(hub_cards::FILE))
                .and_then(|found| serde_json::to_string(&found).map_err(|e| e.to_string()))
                .map(Some),
            "stop-automation-log" => {
                if let Some(reading) = &self.reading {
                    reading.stop.store(true, Ordering::Relaxed);
                }
                Ok(None)
            }
            "prepare-fix" => match &mut self.bench {
                Some(bench) => bench.run(&command.repair),
                None => Err(ONLY_WINDOWS.to_owned()),
            }
            .map(|text| {
                good = text;
                None
            }),
            "prepare-look" => self.prepare(&command.prepare).map(Some),
            "printer-look" => match &mut self.printers {
                Some(desk) => desk
                    .look()
                    .and_then(|look| serde_json::to_string(&look).map_err(|e| e.to_string()))
                    .map(Some),
                None => Err(ONLY_WINDOWS.to_owned()),
            },
            "printer-fix" | "printer-test" => match &mut self.printers {
                Some(desk) if command.kind == "printer-fix" => desk.fix(&command.printer),
                Some(desk) => desk.test(&command.printer.target, &command.code, &command.when),
                None => Err(ONLY_WINDOWS.to_owned()),
            }
            .map(|text| {
                good = text;
                None
            }),
            _ => Err("O Ao Lado deste computador é antigo e não sabe fazer isto.".to_owned()),
        };
        let ok = done.is_ok();
        let (output, message) = match done {
            Ok(output) => (output, good),
            Err(message) => (None, message),
        };
        self.results.push(Outcome {
            command_id: command.id,
            ok,
            message,
            output,
        });
    }

    /// Quem manda escolhe o dia e o bico, e mais nada: a pasta é a do webPosto deste computador.
    fn start_reading(&mut self, command: Command) -> Result<(), String> {
        if self.reading.is_some() {
            return Err("Já há uma leitura andando neste computador. Espere um minuto.".to_owned());
        }
        let folder = self
            .watcher
            .as_ref()
            .and_then(Watcher::automation_folder)
            .ok_or("Este computador não tem webPosto.")?;
        let ask = Ask::new(&command.day, &command.pump)?;
        let clock = Clock {
            now: self.machine.time(),
            offset: self.machine.utc_offset(),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (send, answer) = channel();
        let flag = stop.clone();
        let bell = self.bell.clone();
        std::thread::Builder::new()
            .name("leitura-da-automacao".to_owned())
            .spawn(move || {
                let found = automation_log::read(&folder, &ask, clock, &Limits::default(), &flag);
                let text = found.and_then(|f| serde_json::to_string(&f).map_err(|e| e.to_string()));
                // Ninguém mais esperando: a resposta se perde com a linha.
                send.send(text).ok();
                bell.ring();
            })
            .map_err(|_| "Não deu para começar a leitura.".to_owned())?;
        self.reading = Some(Reading {
            command_id: command.id,
            stop,
            answer,
        });
        Ok(())
    }

    /// Sem parâmetro nenhum: quem manda não escolhe onde procurar.
    fn start_search(&mut self, command_id: String) -> Result<(), String> {
        if self.search.is_some() {
            return Err("Já há uma procura andando neste computador. Espere um minuto.".to_owned());
        }
        let shelves = self.shelves.clone().ok_or(ONLY_WINDOWS)?;
        let watcher = self.watcher.as_mut();
        let ask = watcher
            .and_then(Watcher::where_to_look)
            .ok_or("Este computador não tem webPosto.")?;
        let stop = Arc::new(AtomicBool::new(false));
        let (send, answer) = channel();
        let flag = stop.clone();
        let bell = self.bell.clone();
        std::thread::Builder::new()
            .name("procura-de-copias".to_owned())
            .spawn(move || {
                let found = copies::look(shelves.as_ref(), &ask, &copies::Limits::default(), &flag);
                let text = found.and_then(|f| serde_json::to_string(&f).map_err(|e| e.to_string()));
                // Ninguém mais esperando: a resposta se perde com a linha.
                send.send(text).ok();
                bell.ring();
            })
            .map_err(|_| "Não deu para começar a procura.".to_owned())?;
        self.search = Some(Reading {
            command_id,
            stop,
            answer,
        });
        Ok(())
    }

    fn start_inquiry(&mut self, command_id: String, drives: bool) -> Result<(), String> {
        if self.inquiry.is_some() {
            return Err(
                "Já há uma investigação andando neste computador. Espere um minuto.".to_owned(),
            );
        }
        let witness = self.witness.clone().ok_or(ONLY_WINDOWS)?;
        let time = self.machine.time();
        let (send, answer) = channel();
        std::thread::Builder::new()
            .name("investigacao".to_owned())
            .spawn(move || {
                let found = evidence::look(witness.as_ref(), drives, time);
                // Ninguém mais esperando: a resposta se perde com a linha.
                send.send(serde_json::to_string(&found).map_err(|e| e.to_string()))
                    .ok();
            })
            .map_err(|_| "Não deu para começar a investigação.".to_owned())?;
        self.inquiry = Some(Reading {
            command_id,
            stop: Arc::new(AtomicBool::new(false)),
            answer,
        });
        Ok(())
    }

    fn start_weekly(&mut self, command_id: String, now: Instant) -> Result<(), String> {
        if self.weekly.is_near(now) {
            return Err("Este computador já vai reiniciar.".to_owned());
        }
        if let Some(why) = self.busy(now, false) {
            self.told_weekly(command_id, Ok(weekly::Outcome::Busy { why }));
            return Ok(());
        }
        self.weekly.begin(command_id)
    }

    /// O aviso acabou: reinicia, ou diz por que não.
    fn turn_weekly(&mut self, now: Instant) {
        let root = self.watcher.as_ref().and_then(Watcher::root);
        self.weekly.check_left(now, root.as_deref());
        let Some((command_id, reply)) = self.weekly.answered() else {
            return;
        };
        let agreed = reply == weekly::Reply::Agreed;
        let done = match reply {
            weekly::Reply::Failed(why) => Err(why),
            weekly::Reply::Postponed => Ok(weekly::Outcome::Postponed),
            weekly::Reply::Go | weekly::Reply::Agreed => match self.busy(now, agreed) {
                Some(why) => Ok(weekly::Outcome::Busy { why }),
                None => self.weekly.restart(now, root.as_deref()),
            },
        };
        self.told_weekly(command_id, done);
    }

    fn close_pdv(&mut self, now: Instant) -> Result<String, String> {
        let watcher = self
            .watcher
            .as_mut()
            .ok_or("Este computador não tem webPosto.")?;
        if watcher.is_updating() {
            return Err("O webPosto está sendo atualizado. Espere terminar.".to_owned());
        }
        let root = watcher.root().ok_or("Este computador não tem webPosto.")?;
        // Os números de agora são a prova de por que ele travou.
        watcher.look_at_pdv(now);
        self.weekly.close_pdv(&root)
    }

    fn told_weekly(&mut self, command_id: String, done: Result<weekly::Outcome, String>) {
        let done = done.and_then(|o| serde_json::to_string(&o).map_err(|e| e.to_string()));
        let (output, message) = match done {
            Ok(text) => (Some(text), String::new()),
            Err(message) => (None, message),
        };
        self.results.push(Outcome {
            command_id,
            ok: output.is_some(),
            message,
            output,
        });
    }

    fn busy(&mut self, now: Instant, agreed: bool) -> Option<Busy> {
        if self.weekly.is_visited() {
            return Some(Busy::Visited);
        }
        let reading = [&self.reading, &self.search, &self.inquiry];
        if reading.iter().any(|slot| slot.is_some()) {
            return Some(Busy::Working);
        }
        let watcher = self.watcher.as_mut()?;
        if watcher.is_updating() {
            return Some(Busy::Updating);
        }
        let (quiet, sign) = watcher.quiet_for(now, agreed);
        (quiet < CALM).then_some(match sign {
            Some(Sign::Selling) => Busy::Selling,
            Some(Sign::Screen) => Busy::Screen,
            Some(Sign::Typing) => Busy::Typing,
            // Começou a olhar há pouco, ou viu uma linha desconhecida.
            Some(Sign::Unsure) | None => Busy::Unsure,
        })
    }

    fn collect_reading(&mut self) {
        for slot in [&mut self.reading, &mut self.search, &mut self.inquiry] {
            self.results.extend(collect(slot));
        }
    }

    fn prepare(&mut self, order: &prepare::Order) -> Result<String, String> {
        let surveyor = self.surveyor.as_mut().ok_or(ONLY_WINDOWS)?;
        let drives = self.tuner.as_mut().map_or(vec![], |t| t.drives());
        let printers = self.printers.as_mut().and_then(|desk| desk.look().ok());
        let mut look = prepare::look(surveyor.as_mut(), order, drives, printers)?;
        if let Some(bench) = &mut self.bench {
            look.undo = bench.undoable();
            look.chosen = bench.chosen_offset();
            look.keeps = true;
            look.doubt = self.hour == Some(Hour::Doubt);
        }
        serde_json::to_string(&look).map_err(|e| e.to_string())
    }

    fn tune(&mut self, command: &Command) -> Result<String, String> {
        let tuner = self.tuner.as_mut().ok_or(ONLY_WINDOWS)?;
        let answer = match command.kind.as_str() {
            "tune-look" => serde_json::to_string(&tune::look(tuner.as_mut())),
            "tune-clean" => serde_json::to_string(&tune::clean(tuner.as_mut(), &command.keys)),
            "tune-starter" => {
                tuner.switch_starter(&command.starter, command.on)?;
                Ok("{}".to_owned())
            }
            _ => {
                tuner.free_station(command.on)?;
                Ok("{}".to_owned())
            }
        };
        answer.map_err(|e| e.to_string())
    }

    fn file(&mut self, command: &Command) -> Result<String, String> {
        let private = self.path.parent().unwrap_or(&self.path).to_owned();
        let watcher = self
            .watcher
            .as_mut()
            .ok_or("Este computador não tem webPosto.")?;
        let answer = match command.kind.as_str() {
            "list-files" if command.path.is_empty() => serde_json::to_string(&watcher.shortcuts()),
            "list-files" => serde_json::to_string(&files::list(&command.path, &private)?),
            "read-file" => {
                let mut found = files::read(&command.path, &private)?;
                found.database = watcher.database_of(&found.path).is_some();
                serde_json::to_string(&found)
            }
            _ => {
                let mut saved = files::write(
                    &command.path,
                    &command.text,
                    &command.version,
                    &command.stamp,
                    &private,
                )?;
                if command.apply {
                    saved.apply_error = watcher.reload_database(&command.path).err();
                }
                serde_json::to_string(&saved)
            }
        };
        answer.map_err(|e| e.to_string())
    }

    /// Primeiro o fuso, depois a hora. Mudar só a hora de quem compensou o fuso à mão poria as
    /// vendas uma hora fora.
    fn keep_time(
        &mut self,
        expected: Option<Expected>,
        local: i64,
        server: i64,
        took: Duration,
        now: Instant,
    ) {
        let Some((expected, bench)) = expected.zip(self.bench.as_mut()) else {
            return self.set_clock(local, server, took, now);
        };
        bench.measured(0);
        if took > SLOW {
            return;
        }
        let ahead = local - server;
        bench.measured(ahead);
        let offset = (self.machine.utc_offset() / 60) as i32;
        let noronha = offset == -120 && self.machine.zone() == "UTC-02";
        let verdict = zone::judge(expected, bench.known(), offset, ahead, noronha);
        let again = self.seen.replace(verdict) == Some(verdict);
        self.holding = verdict != Verdict::Right && zone::whole_hours(ahead).is_some();
        if let (Verdict::Wrong(right), true, true) = (verdict, again, self.zone_try.may(now)) {
            return self.set_zone(offset, right, ahead, now);
        }
        if verdict == Verdict::Right {
            self.zone_try.clear();
        }
        if !self.holding {
            self.set_clock(local, server, took, now);
        }
        let calm = verdict == Verdict::Right && ahead.abs() < TOLERATED;
        if calm {
            self.turn_automatic(offset, now);
        }
        let hour = match verdict {
            Verdict::Doubt if again => Hour::Doubt,
            Verdict::Wrong(_) if self.zone_try.failed => Hour::Zone,
            Verdict::Right if self.watchmaker.has_failed() => Hour::Clock,
            Verdict::Right if calm && self.automatic_try.failed => Hour::Automatic,
            Verdict::Right if calm => Hour::Right,
            // Ainda não se tem certeza: vale o que se disse antes.
            _ => return,
        };
        self.hour = Some(hour);
    }

    fn set_zone(&mut self, from: i32, right: i32, ahead: i64, now: Instant) {
        let Some(bench) = &mut self.bench else {
            return;
        };
        let known_bad = self.zone_try.failed;
        let done = bench.keep_zone(right);
        self.seen = None;
        self.zone_try.tried(done.is_ok(), now);
        let (ok, message) = match done {
            Ok(false) => return,
            Ok(true) => {
                self.holding = false;
                let by_hand = zone::whole_hours(ahead) == Some(right - from);
                // A hora foi junto. Quem compensou o fuso à mão nem viu a parede mudar.
                if ahead.abs() >= TOLERATED && !by_hand {
                    self.clock = Some(ClockFix {
                        ahead_seconds: ahead / 1_000,
                        ok: true,
                        message: String::new(),
                    });
                }
                (true, String::new())
            }
            Err(message) => {
                self.hour = Some(Hour::Zone);
                (false, message)
            }
        };
        // Cada hora uma tentativa, e não uma linha no histórico.
        if ok || !known_bad {
            self.zone = Some(ZoneFix {
                from,
                to: right,
                automatic: false,
                ok,
                message,
            });
        }
    }

    fn turn_automatic(&mut self, offset: i32, now: Instant) {
        if self.machine.is_automatic() != Some(false) {
            self.automatic_try.clear();
            return;
        }
        let Some(bench) = self.bench.as_mut().filter(|_| self.automatic_try.may(now)) else {
            return;
        };
        let known_bad = self.automatic_try.failed;
        let done = bench.keep_automatic();
        self.automatic_try.tried(done.is_ok(), now);
        if done == Ok(false) || (done.is_err() && known_bad) {
            return;
        }
        self.zone = Some(ZoneFix {
            from: offset,
            to: offset,
            automatic: true,
            ok: done.is_ok(),
            message: done.err().unwrap_or_default(),
        });
    }

    fn set_clock(&mut self, local: i64, server: i64, took: Duration, now: Instant) {
        let Some(ahead) = self.watchmaker.error(local, server, took, now) else {
            return;
        };
        let done = self.machine.move_clock(-ahead);
        self.watchmaker.tried(done.is_ok(), now);
        self.clock = Some(ClockFix {
            ahead_seconds: ahead / 1_000,
            ok: done.is_ok(),
            message: done.err().unwrap_or_default(),
        });
    }

    fn ask(
        &self,
        transport: &impl Transport,
        registration: &Registration,
        body: &Sync,
    ) -> Option<Answer> {
        let body = serde_json::to_string(body).ok()?;
        let reply = transport
            .send(&device_request(registration, "sync", body))
            .ok()?;
        (reply.status == 200)
            .then(|| serde_json::from_str(&reply.body).ok())
            .flatten()
    }
}

/// `None`: ainda está andando, ou não há nenhuma.
fn collect(slot: &mut Option<Reading>) -> Option<Outcome> {
    let done = match slot.as_ref()?.answer.try_recv() {
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err("A leitura parou no meio.".to_owned()),
        Ok(done) => done,
    };
    let reading = slot.take()?;
    let (output, message) = match done {
        Ok(text) => (Some(text), String::new()),
        Err(message) => (None, message),
    };
    Some(Outcome {
        command_id: reading.command_id.clone(),
        ok: output.is_some(),
        message,
        output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::Postgres;
    use crate::pay::{Antivirus, Firewall, Listener};
    use crate::protocol::{Reply, Request};
    use crate::station::{Part, Service, State};
    use serde_json::{json, Value};
    use std::cell::RefCell;

    fn process(pid: u32, path: &str, processor: f32, megabytes: u64) -> Process {
        Process {
            pid,
            path: path.to_owned(),
            file: path.rsplit(['\\', '/']).next().unwrap().to_owned(),
            title: None,
            processor,
            memory_bytes: megabytes << 20,
            disk_bytes_per_second: 0,
        }
    }

    const CHROME: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";

    #[test]
    fn so_abre_o_banco_para_uma_pessoa_sem_a_senha_do_postgres() {
        let order = |user: &str, password: &str, more: &str| -> bool {
            let text = format!(
                r#"{{"id":"1","kind":"run-sql","sql":"SELECT 1","user":"{user}","password":"{password}"{more}}}"#
            );
            serde_json::from_str::<Command>(&text).unwrap().may_open()
        };
        const OPENS: &str = r#","opens":true"#;
        assert!(order("postgres", "", OPENS));
        // Servidor antigo não manda a marca.
        assert!(!order("postgres", "", ""));
        assert!(!order("postgres", "", r#","opens":true,"auto":true"#));
        assert!(!order("postgres", "x", OPENS));
        assert!(!order("suporte", "", OPENS));
    }

    #[test]
    fn junta_os_processos_do_mesmo_programa() {
        let mut first = process(1, CHROME, 30.0, 500);
        first.title = Some("Google Chrome".into());
        let list = programs(
            &[
                process(3, r"C:\Apps\gestor.exe", 14.0, 640),
                first,
                process(2, &CHROME.to_uppercase(), 8.0, 700),
            ],
            "",
        );
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Google Chrome");
        assert_eq!((list[0].count, list[0].processor), (2, 38.0));
        assert_eq!(list[0].memory_bytes, 1200 << 20);
        assert_eq!(list[1].name, "Gestor");
        // O caminho, que traz o nome da pessoa, não sai daqui.
        assert!(!serde_json::to_string(&list)
            .unwrap()
            .contains("Program Files"));
    }

    #[test]
    fn o_que_derruba_o_computador_fica_protegido() {
        let own = r"C:\Program Files\AoLado\aolado.exe";
        for path in [
            "",
            own,
            r"C:\Windows\explorer.exe",
            r"C:\Windows\System32\lsass.exe",
            r"C:\ProgramData\Microsoft\Windows Defender\Platform\4.18\MsMpEng.exe",
            r"D:\WINDOWS\system32\svchost.exe",
            "/usr/lib/systemd/systemd",
        ] {
            assert!(is_protected(&process(4, path, 0.0, 0), own), "{path}");
        }
        for path in [
            CHROME,
            r"C:\Users\Ana\AppData\Local\WhatsApp\WhatsApp.exe",
            r"C:\Sistema\gestor.exe",
            "/usr/bin/firefox",
        ] {
            assert!(!is_protected(&process(9, path, 0.0, 0), own), "{path}");
        }
    }

    #[test]
    fn com_programa_demais_ficam_os_que_pesam() {
        let mut list: Vec<_> = (0..200)
            .map(|i| process(i, &format!(r"C:\Apps\p{i}.exe"), 0.0, u64::from(i)))
            .collect();
        list[0].processor = 90.0;
        let programs = programs(&list, "");
        assert_eq!(programs.len(), MAX_PROGRAMS);
        assert_eq!(
            programs[0].file, "p0.exe",
            "leve na memória, pesado no processador"
        );
        assert!(programs.iter().any(|p| p.file == "p199.exe"));
    }

    #[derive(Default)]
    struct Fake {
        measured: usize,
        described: usize,
        ended: Vec<String>,
        time: Option<i64>,
        moved: Vec<i64>,
        asked_time: usize,
    }

    impl Machine for Fake {
        fn details(&mut self) -> Details {
            self.described += 1;
            Details {
                system: "Windows 11".into(),
                processor: "i5".into(),
                cores: 6,
                memory_bytes: 8,
                graphics: None,
                model: None,
                hostname: "PC".into(),
                user: None,
                booted_at: None,
                addresses: vec![],
                app_version: "1".into(),
                disks: vec![],
                windows: None,
            }
        }
        fn time(&self) -> i64 {
            self.time.unwrap_or(1_000_000)
        }
        fn move_clock(&mut self, milliseconds: i64) -> Result<(), String> {
            self.time = Some(self.time() + milliseconds);
            self.moved.push(milliseconds);
            Ok(())
        }
        fn ask_time(&mut self) {
            self.asked_time += 1;
        }
        fn usage(&mut self) -> Usage {
            self.measured += 1;
            Usage {
                processor: 1.0,
                memory_used_bytes: 1,
                memory_total_bytes: 2,
                disk_bytes_per_second: 0,
                received_bytes_per_second: 0,
                sent_bytes_per_second: 0,
                programs: vec![],
            }
        }
        fn end_program(&mut self, key: &str) -> Result<(), String> {
            self.ended.push(key.to_owned());
            if key == "sistema" {
                return Err("É do sistema.".into());
            }
            Ok(())
        }
    }

    /// Responde na ordem, e a última resposta se repete.
    struct Api(RefCell<Vec<Value>>, RefCell<Vec<Value>>);

    impl Api {
        fn new(answers: &[Value]) -> Self {
            Self(
                RefCell::new(answers.iter().rev().cloned().collect()),
                RefCell::default(),
            )
        }
        fn sent(&self) -> Vec<Value> {
            self.1.borrow().clone()
        }
    }

    impl Transport for Api {
        fn send(&self, request: &Request) -> Result<Reply, String> {
            assert!(request.url.ends_with("/api/devices/sync"));
            self.1
                .borrow_mut()
                .push(serde_json::from_str(&request.body).unwrap());
            let mut left = self.0.borrow_mut();
            let body = if left.len() > 1 {
                left.pop().unwrap()
            } else {
                left[0].clone()
            };
            if body.is_null() {
                return Err("sem rede".into());
            }
            Ok(Reply {
                status: 200,
                body: body.to_string(),
                cookies: vec![],
            })
        }
    }

    fn maintenance(name: &str) -> Maintenance<Fake> {
        let sample: Value =
            serde_json::from_str(include_str!("../fixtures/api-ticket.json")).unwrap();
        let dir = std::env::temp_dir().join(format!("ao-lado-m-{}-{name}", std::process::id()));
        let path = dir.join("registro.json");
        let registration = Registration {
            api: "https://api.test".into(),
            computer_id: "pc-1".into(),
            device_token: "segredo".into(),
            ticket_public_key: sample["publicKey"].as_str().unwrap().into(),
        };
        device::save(&path, &registration).unwrap();
        Maintenance::new(path, Fake::default())
    }

    fn quiet(watched: bool) -> Value {
        json!({ "watched": watched, "commands": [] })
    }

    #[test]
    fn so_mede_enquanto_alguem_olha() {
        let api = Api::new(&[quiet(false), quiet(true), quiet(true), quiet(false)]);
        let mut m = maintenance("mede");
        let start = Instant::now();
        for second in 0..60 {
            m.tick(&api, start + Duration::from_secs(second));
        }
        assert_eq!(m.machine.measured, 2);
        assert_eq!(m.machine.described, 1, "o retrato vai uma vez");
        // 0, 10 (olhando), 12, 14 (parou), 24, 34, 44, 54.
        assert_eq!(api.sent().len(), 8);
        m.tick(&api, start + DETAILS_EVERY + IDLE);
        assert_eq!(m.machine.described, 2);
    }

    #[test]
    fn a_marca_so_viaja_quando_muda() {
        let mut with_brand = quiet(false);
        with_brand["brand"] =
            json!({ "version": "v1", "name": "JS System", "color": "#0024a8", "logo": null });
        let api = Api::new(&[with_brand, quiet(false)]);
        let m = maintenance("marca");
        let shelf = m.path.with_file_name("marca.json");
        let mut m = m.branded(shelf.clone());
        let start = Instant::now();
        for second in [0, 10] {
            m.tick(&api, start + Duration::from_secs(second));
        }
        let told: Vec<_> = api.sent().iter().map(|s| s["brand"].clone()).collect();
        assert_eq!(told, [json!(""), json!("v1")]);
        assert_eq!(crate::brand::load(&shelf).unwrap().name, "JS System");
    }

    /// Uma rede em que só a porta da tela está fechada.
    struct Blocked;
    impl network::Wire for Blocked {
        fn cards(&self) -> Option<Vec<network::Card>> {
            None
        }
        fn clashes(&self, _: Duration) -> Vec<network::Clash> {
            vec![]
        }
        fn gateway_answers(&self, _: std::net::Ipv4Addr) -> bool {
            true
        }
        fn web(&self) -> Option<bool> {
            Some(true)
        }
        fn reaches_calls(&self) -> bool {
            true
        }
        fn reaches_screen(&self) -> bool {
            false
        }
        fn registered(&self) -> Option<bool> {
            Some(true)
        }
    }

    #[test]
    fn o_que_ha_com_a_rede_vai_uma_vez_por_olhada() {
        let api = Api::new(&[quiet(false)]);
        let mut m = maintenance("rede").inspecting(Arc::new(Blocked));
        let start = Instant::now();
        m.tick(&api, start);
        std::thread::sleep(Duration::from_millis(200));
        for second in 1..60 {
            m.tick(&api, start + Duration::from_secs(second));
        }
        let sent = api.sent();
        let told: Vec<_> = sent.iter().filter_map(|s| s.get("network")).collect();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0]["access"]["screen"], false);
    }

    /// Ligado há uma hora, e com o registro fechado.
    struct Closed;
    impl boot::BootLog for Closed {
        fn up(&self) -> Duration {
            Duration::from_secs(3_600)
        }
        fn events(&self, _: Duration) -> Option<String> {
            None
        }
    }

    #[test]
    fn ha_quanto_tempo_esta_ligado_vai_com_o_retrato() {
        let api = Api::new(&[quiet(false)]);
        let mut m = maintenance("partida").explaining(Arc::new(Closed));
        let start = Instant::now();
        for second in 0..60 {
            m.tick(&api, start + Duration::from_secs(second));
        }
        let sent = api.sent();
        assert!(sent.len() > 2);
        let told: Vec<_> = sent.iter().filter_map(|s| s.get("boot")).collect();
        assert_eq!(told, [&serde_json::json!({ "up": 3_600 })]);
        assert!(sent[0].get("details").is_some());
    }

    /// Um posto em que nada importa, a não ser que é um posto.
    struct Posto(PathBuf);
    impl Station for Posto {
        fn root(&self) -> Option<PathBuf> {
            Some(self.0.clone())
        }
        fn service(&mut self, part: &Part) -> Service {
            let is_open = part.key == "pdv" && self.0.join("QualityPDV_PAF.exe").is_file();
            Service {
                state: if is_open {
                    State::Running
                } else {
                    State::Missing
                },
                automatic: false,
            }
        }
        fn start(&mut self, _: &Part) -> Result<(), String> {
            Ok(())
        }
        fn kill(&mut self, _: &Part) -> Result<(), String> {
            Ok(())
        }
        fn updating(&mut self) -> bool {
            false
        }
        fn program(&mut self, _: &Part) -> Option<PathBuf> {
            None
        }
        fn file_version(&self, _: &std::path::Path) -> Option<String> {
            None
        }
        fn databases(&mut self) -> Vec<Postgres> {
            vec![]
        }
        fn reload_database(&mut self, _: &Postgres) -> Result<(), String> {
            Ok(())
        }
        fn listener(&mut self, _: u16) -> Option<Listener> {
            None
        }
        fn end_process(&mut self, _: u32) -> Result<(), String> {
            Ok(())
        }
        fn firewall(&mut self) -> Firewall {
            Firewall::default()
        }
        fn open_port(&mut self, _: u16) -> Result<(), String> {
            Ok(())
        }
        fn antivirus(&mut self) -> Antivirus {
            Antivirus::default()
        }
        fn trust_services(&mut self) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn le_e_grava_o_arquivo_e_nao_mostra_a_propria_chave() {
        let folder = std::env::temp_dir().join(format!("ao-lado-m-{}-texto", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("PDV.ini");
        std::fs::write(&file, "IP=1\r\n").unwrap();
        let mut m = maintenance("arquivo").watching(Box::new(Posto(folder)));
        let key = m.path.clone();
        let mut go = |order: Value| {
            let api = Api::new(&[
                json!({ "watched": false, "fast": true, "commands": [order] }),
                quiet(false),
            ]);
            m.next = None;
            m.tick(&api, Instant::now());
            api.sent()[1]["results"][0].clone()
        };
        let read = go(json!({ "id": "1", "kind": "read-file", "path": file }));
        let found: Value = serde_json::from_str(read["output"].as_str().unwrap()).unwrap();
        assert_eq!(found["text"], "IP=1\n");
        assert_eq!(found["database"], false);
        let saved = go(json!({
            "id": "2", "kind": "write-file", "path": file, "text": "IP=2\n",
            "version": found["version"], "stamp": "20261231-1500", "apply": false,
        }));
        let saved: Value = serde_json::from_str(saved["output"].as_str().unwrap()).unwrap();
        assert!(saved["applyError"].is_null());
        assert_eq!(std::fs::read(&file).unwrap(), b"IP=2\r\n");
        let key = go(json!({ "id": "3", "kind": "read-file", "path": key }));
        assert_eq!(key["ok"], false);
        assert!(!key.to_string().contains("segredo"));
        let list = go(json!({ "id": "4", "kind": "list-files", "path": "" }));
        assert!(list["output"].as_str().unwrap().contains("folders"));
    }

    #[test]
    fn cartoes_da_automacao_nao_aceitam_outro_arquivo() {
        let mut m = maintenance("cartoes");
        let order = json!({ "id": "1", "kind": "read-hub-cards", "path": m.path });
        let api = Api::new(&[
            json!({ "watched": false, "commands": [order] }),
            quiet(false),
        ]);
        m.tick(&api, Instant::now());
        let result = api.sent()[1]["results"][0].clone();
        assert_eq!(result["ok"], true);
        // O registro existe, e mesmo assim a resposta é a de quem não achou o da EZTech.
        let found: Value = serde_json::from_str(result["output"].as_str().unwrap()).unwrap();
        assert_eq!(found["found"], false);
        assert!(!result.to_string().contains("segredo"));
    }

    #[test]
    fn le_a_automacao_sem_prender_o_vigia_e_sem_aceitar_caminho() {
        let root = std::env::temp_dir().join(format!("ao-lado-m-{}-automacao", std::process::id()));
        let folder = root.join("LOG").join("webPostoLeituraAutomacao");
        std::fs::create_dir_all(&folder).unwrap();
        let line = "1970-01-01 00:10:00.000 Lendo\n";
        std::fs::write(folder.join("webPostoLeituraAutomacao.log"), line).unwrap();
        let mut m = maintenance("automacao").watching(Box::new(Posto(root)));
        // 1º de janeiro de 1970, 06:00 no posto.
        m.machine.time = Some(9 * 3_600_000);
        let mut go = |order: Value| {
            let api = Api::new(&[
                json!({ "watched": false, "fast": true, "commands": [order] }),
                quiet(false),
            ]);
            for _ in 0..200 {
                m.next = None;
                m.tick(&api, Instant::now());
                let sent = api.sent();
                let done = sent.iter().find_map(|s| s["results"].get(0).cloned());
                if let Some(done) = done {
                    return done;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("não respondeu");
        };
        let read = |day: &str, pump: &str| {
            json!({ "id": "1", "kind": "read-automation-log", "day": day, "pump": pump,
                "path": "/etc", "folder": "/etc" })
        };
        let found = go(read("1970-01-01", "3"));
        assert_eq!(
            (&found["commandId"], &found["ok"]),
            (&json!("1"), &json!(true))
        );
        let found: Value = serde_json::from_str(found["output"].as_str().unwrap()).unwrap();
        assert_eq!(
            found["gaps"],
            json!([["00:00", "00:10"], ["00:10", "06:00"]])
        );
        for (day, pump) in [("../../etc", ""), ("1970-01-01", "../x")] {
            assert_eq!(go(read(day, pump))["ok"], false);
        }
        let stop = go(json!({ "id": "2", "kind": "stop-automation-log" }));
        assert_eq!(stop["ok"], true, "parar sem leitura não é erro");
    }

    /// Um disco só, a pasta de teste, sem ninguém.
    struct OneDisk(PathBuf);
    impl copies::Shelves for OneDisk {
        fn volumes(&self) -> Vec<copies::Volume> {
            vec![copies::Volume {
                root: self.0.clone(),
                disk: Some(0),
                usb: false,
                system: true,
            }]
        }
        fn people(&self) -> Vec<PathBuf> {
            vec![]
        }
        fn tasks(&self) -> Option<Vec<copies::Task>> {
            None
        }
    }

    #[test]
    fn investiga_numa_linha_propria_e_responde_na_volta_seguinte() {
        let answer = |m: &mut Maintenance<Fake>| {
            let order = json!({ "id": "1", "kind": "investigate", "drives": true });
            let ordered = json!({ "watched": false, "commands": [order] });
            let api = Api::new(&[ordered, quiet(false)]);
            let start = Instant::now();
            for turn in 0..50 {
                m.tick(&api, start + Duration::from_secs(turn * 10));
                let done = api.sent().iter().find_map(|s| s["results"].get(0).cloned());
                if let Some(done) = done {
                    return done;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("não respondeu");
        };
        let mut m = maintenance("investiga").witnessing(Arc::new(evidence::tests::Seen));
        let done = answer(&mut m);
        assert_eq!(done["ok"], true, "{done}");
        let found: Value = serde_json::from_str(done["output"].as_str().unwrap()).unwrap();
        assert_eq!(found["crashes"][0]["program"], "Pdv.exe");
        assert_eq!(
            answer(&mut maintenance("investiga-nao"))["message"],
            ONLY_WINDOWS
        );
    }

    /// Ligado há uma hora, e com nada no registro.
    struct Empty;
    impl boot::BootLog for Empty {
        fn up(&self) -> Duration {
            Duration::from_secs(3_600)
        }
        fn events(&self, _: Duration) -> Option<String> {
            Some(String::new())
        }
    }

    #[test]
    fn o_passado_so_vai_quando_a_api_pede() {
        let asks = json!({ "watched": false, "commands": [], "past": true });
        let run = |answers: &[Value]| {
            let api = Api::new(answers);
            let mut m = maintenance("passado").explaining(Arc::new(Empty));
            let start = Instant::now();
            for turn in 0..20 {
                m.tick(&api, start + Duration::from_secs(turn * 10));
                std::thread::sleep(Duration::from_millis(5));
            }
            let sent = api.sent();
            sent.iter().filter(|s| s.get("past").is_some()).count()
        };
        assert_eq!(run(&[quiet(false)]), 0);
        assert_eq!(run(&[asks, quiet(false)]), 1);
    }

    #[test]
    fn procura_a_copia_sem_prender_o_vigia_e_sem_aceitar_caminho() {
        let root = std::env::temp_dir().join(format!("ao-lado-m-{}-copia", std::process::id()));
        std::fs::create_dir_all(root.join("Quality")).unwrap();
        let file = std::fs::File::create(root.join("Quality/posto.backup")).unwrap();
        file.set_len(5 * 1024 * 1024).unwrap();
        let order = json!({ "id": "1", "kind": "copy-look", "path": "/etc" });
        let answer = |m: &mut Maintenance<Fake>| {
            let commands = json!({ "watched": false, "commands": [order] });
            let api = Api::new(&[commands, quiet(false)]);
            for _ in 0..200 {
                m.next = None;
                m.tick(&api, Instant::now());
                let sent = api.sent();
                if let Some(done) = sent.iter().find_map(|s| s["results"].get(0)) {
                    return done.clone();
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("não respondeu");
        };
        let station = || Box::new(Posto(root.join("Quality")));
        let mut m = maintenance("copia")
            .watching(station())
            .keeping(Arc::new(OneDisk(root.clone())));
        let done = answer(&mut m);
        assert_eq!(
            (&done["commandId"], &done["ok"]),
            (&json!("1"), &json!(true))
        );
        let found: Value = serde_json::from_str(done["output"].as_str().unwrap()).unwrap();
        assert_eq!(found["files"].as_array().unwrap().len(), 1);
        assert_eq!(found["files"][0]["disk"], 0);
        assert!(found["tasks"].is_null());
        // Sem webPosto, ou fora do Windows, diz por quê.
        let mut without = maintenance("copia-sem").keeping(Arc::new(OneDisk(root.clone())));
        assert_eq!(answer(&mut without)["ok"], false);
        let mut linux = maintenance("copia-linux").watching(station());
        assert_eq!(answer(&mut linux)["message"], ONLY_WINDOWS);
    }

    fn empty() -> PathBuf {
        std::env::temp_dir().join("ao-lado-posto-vazio")
    }

    /// Um computador que responde ao aviso o que o teste mandar.
    #[derive(Default)]
    struct Shy {
        reply: std::sync::Mutex<Option<weekly::Reply>>,
        visited: AtomicBool,
        restarts: std::sync::atomic::AtomicUsize,
        refuses: AtomicBool,
        /// O Windows ainda com alguém dentro.
        in_use: AtomicBool,
        open: std::sync::Mutex<Vec<weekly::Running>>,
        /// Quem não fecha por bem, e quem nem à força.
        stubborn: Vec<u32>,
        immortal: Vec<u32>,
        did: std::sync::Mutex<Vec<String>>,
    }
    impl Shy {
        fn opening(programs: &[(u32, &str)]) -> Self {
            let open = programs.iter().map(|(pid, path)| weekly::Running {
                pid: *pid,
                path: (*path).to_owned(),
            });
            Self {
                open: std::sync::Mutex::new(open.collect()),
                ..Self::default()
            }
        }
        fn note(&self, what: String) {
            self.did.lock().unwrap().push(what);
        }
        fn did(&self) -> Vec<String> {
            self.did.lock().unwrap().clone()
        }
        fn close(&self, pid: u32, strong: &[u32]) {
            let keeps = |p: &weekly::Running| p.pid != pid || strong.contains(&pid);
            self.open.lock().unwrap().retain(keeps);
        }
    }
    impl Restarter for Shy {
        fn warn(&self, _: &str, text: &str, wait: Duration) -> weekly::Reply {
            assert!(text.contains("Cancelar") && wait == weekly::NOTICE);
            loop {
                if let Some(reply) = self.reply.lock().unwrap().take() {
                    return reply;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        fn is_visited(&self) -> bool {
            self.visited.load(Ordering::Relaxed)
        }
        fn restart(&self) -> Result<(), String> {
            self.note("reinicia".into());
            if self.refuses.load(Ordering::Relaxed) {
                return Err("O Windows não deixou reiniciar.".into());
            }
            self.restarts.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        /// Pelo começo do nome, de propósito: quem confere o resto é a regra.
        fn running(&self, program: &str) -> Vec<weekly::Running> {
            let start = program.trim_end_matches(".exe");
            let open = self.open.lock().unwrap();
            let like = |p: &&weekly::Running| p.path.to_lowercase().contains(start);
            open.iter().filter(like).cloned().collect()
        }
        fn ask_to_close(&self, program: &weekly::Running) {
            self.note(format!("pede {}", program.pid));
            self.close(
                program.pid,
                &[&self.stubborn[..], &self.immortal[..]].concat(),
            );
        }
        fn end(&self, program: &weekly::Running) {
            self.note(format!("encerra {}", program.pid));
            self.close(program.pid, &self.immortal);
        }
        fn is_in_use(&self) -> bool {
            self.in_use.load(Ordering::Relaxed)
        }
        fn give_up(&self) {
            self.note("desiste".into());
        }
        fn tell(&self, _: &str, text: &str) {
            assert!(text.contains("Abra o PDV"));
            self.note("recado".into());
        }
        fn patience(&self) -> Duration {
            Duration::from_millis(20)
        }
    }

    /// Manda reiniciar, deixa `during` mexer com o aviso na tela, e devolve a resposta.
    fn restart_with(
        name: &str,
        reply: weekly::Reply,
        during: impl Fn(&Shy, &mut Maintenance<Fake>),
    ) -> (Value, usize, Maintenance<Fake>, Instant) {
        let shy = Arc::new(Shy::default());
        let (done, m, at) = restart_on(name, empty(), &shy, reply, during);
        (done, shy.restarts.load(Ordering::Relaxed), m, at)
    }

    fn restart_on(
        name: &str,
        root: PathBuf,
        shy: &Arc<Shy>,
        reply: weekly::Reply,
        during: impl Fn(&Shy, &mut Maintenance<Fake>),
    ) -> (Value, Maintenance<Fake>, Instant) {
        let mut m = maintenance(name)
            .watching(Box::new(Posto(root)))
            .restarting(shy.clone());
        let start = Instant::now();
        m.tick(&Api::new(&[quiet(false)]), start);
        let order = json!({ "id": "1", "kind": "restart-computer" });
        let go = json!({ "watched": false, "commands": [order] });
        let api = Api::new(&[go, quiet(false)]);
        let mut at = start + CALM;
        m.tick(&api, at);
        assert!(api.sent().iter().all(|s| s["results"] == json!([])));
        during(shy, &mut m);
        *shy.reply.lock().unwrap() = Some(reply);
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(10));
            at += IDLE;
            m.tick(&api, at);
            if let Some(done) = api.sent().iter().find_map(|s| s["results"].get(0)) {
                return (done.clone(), m, at);
            }
        }
        panic!("não respondeu");
    }

    #[test]
    fn reinicia_depois_do_aviso_e_nao_comeca_mais_nada() {
        let (done, restarts, mut m, at) = restart_with("semana", weekly::Reply::Go, |_, _| {});
        assert_eq!(
            (&done["commandId"], &done["ok"]),
            (&json!("1"), &json!(true))
        );
        assert_eq!(done["output"], r#"{"state":"going"}"#);
        assert_eq!(restarts, 1);
        let order = json!({ "id": "2", "kind": "end-program", "programKey": "x" });
        let api = Api::new(&[
            json!({ "watched": false, "commands": [order] }),
            quiet(false),
        ]);
        m.tick(&api, at + IDLE);
        assert_eq!(api.sent()[1]["results"][0]["ok"], false);
        assert!(m.machine.ended.is_empty());
    }

    #[test]
    fn adiado_ou_com_gente_dentro_nao_reinicia() {
        let (done, restarts, ..) = restart_with("semana-adia", weekly::Reply::Postponed, |_, _| {});
        assert_eq!(
            (done["output"].as_str(), restarts),
            (Some(r#"{"state":"postponed"}"#), 0)
        );
        // Entrou com o aviso já na tela.
        let (done, restarts, ..) = restart_with("semana-gente", weekly::Reply::Go, |shy, _| {
            shy.visited.store(true, Ordering::Relaxed);
        });
        assert_eq!(
            (done["output"].as_str(), restarts),
            (Some(r#"{"state":"busy","why":"visited"}"#), 0)
        );
        // Uma leitura começou enquanto isso.
        let (done, restarts, ..) = restart_with("semana-leitura", weekly::Reply::Go, |_, m| {
            let (send, answer) = channel();
            std::mem::forget(send);
            m.reading = Some(Reading {
                command_id: "9".into(),
                stop: Arc::default(),
                answer,
            });
        });
        assert_eq!(
            (done["output"].as_str(), restarts),
            (Some(r#"{"state":"busy","why":"working"}"#), 0)
        );
        let why = weekly::Reply::Failed("Não deu para avisar na tela.".into());
        let (done, restarts, ..) = restart_with("semana-tela", why, |_, _| {});
        assert_eq!((&done["ok"], restarts), (&json!(false), 0));
    }

    const PDV: &str = r"C:\Quality\PDV\QualityPDV_PAF.exe";

    fn quality() -> PathBuf {
        PathBuf::from(r"C:\Quality")
    }

    #[test]
    fn fecha_so_o_pdv_e_depois_reinicia() {
        let shy = Arc::new(Shy::opening(&[
            (1, PDV),
            (2, r"C:\Quality\PDV\QualityPDV_PAF_antigo.exe"),
            (3, r"D:\Copia\QualityPDV_PAF.exe"),
        ]));
        let (done, ..) = restart_on("pdv", quality(), &shy, weekly::Reply::Go, |shy, _| {
            assert!(shy.did().is_empty());
        });
        assert_eq!(done["output"], r#"{"state":"going","pdvClosed":true}"#);
        assert_eq!(shy.did(), ["pede 1", "reinicia"]);
        assert_eq!(shy.open.lock().unwrap().len(), 2);
    }

    #[test]
    fn pdv_que_nao_fecha_por_bem_e_encerrado() {
        let shy = Arc::new(Shy {
            stubborn: vec![1],
            ..Shy::opening(&[(1, PDV), (2, PDV)])
        });
        restart_on("pdv-teima", quality(), &shy, weekly::Reply::Go, |_, _| {});
        assert_eq!(shy.did(), ["pede 1", "pede 2", "encerra 1", "reinicia"]);
        // Nem à força: o Windows não é chamado.
        let shy = Arc::new(Shy {
            immortal: vec![1],
            ..Shy::opening(&[(1, PDV)])
        });
        let (done, ..) = restart_on("pdv-preso", quality(), &shy, weekly::Reply::Go, |_, _| {});
        assert_eq!(done["ok"], false);
        assert_eq!(shy.did(), ["pede 1", "encerra 1"]);
    }

    #[test]
    fn com_motivo_para_esperar_o_pdv_fica_aberto() {
        let shy = Arc::new(Shy::opening(&[(1, PDV)]));
        restart_on(
            "pdv-adia",
            quality(),
            &shy,
            weekly::Reply::Postponed,
            |_, _| {},
        );
        let enters = |shy: &Shy, _: &mut Maintenance<Fake>| {
            shy.visited.store(true, Ordering::Relaxed);
        };
        restart_on("pdv-gente", quality(), &shy, weekly::Reply::Go, enters);
        assert!(shy.did().is_empty());
        assert_eq!(shy.open.lock().unwrap().len(), 1);
    }

    /// O PDV escreve com o aviso na tela, e a volta que confere é a primeira a ler.
    #[test]
    fn venda_durante_o_aviso_impede() {
        let root = std::env::temp_dir().join(format!("ao-lado-venda-{}", std::process::id()));
        std::fs::create_dir_all(root.join("LOG/QualityPDV_PAF")).unwrap();
        let log = root.join("LOG/QualityPDV_PAF/QualityPDV_PAF.log");
        std::fs::write(root.join("QualityPDV_PAF.exe"), "").unwrap();
        std::fs::write(&log, "03/01/2027 02:00:00 antes\r\n").unwrap();
        let path = format!("{}/QualityPDV_PAF.exe", root.display());
        let shy = Arc::new(Shy::opening(&[(1, path.as_str())]));
        let sells = |_: &Shy, _: &mut Maintenance<Fake>| {
            let old = std::fs::read_to_string(&log).unwrap();
            let line = "2027-01-03 03:02:00.100 Tform_input_pagamento.tmrConfirmaFecharTimer\r\n";
            std::fs::write(&log, old + line).unwrap();
        };
        let (done, ..) = restart_on("pdv-venda", root.clone(), &shy, weekly::Reply::Go, sells);
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(done["output"], r#"{"state":"busy","why":"selling"}"#);
        assert!(shy.did().is_empty());
    }

    /// Uma noite num posto: duas horas de registro, com `write` escrevendo a cada segundo. Depois, a ordem.
    fn night(name: &str, write: impl Fn(u64) -> Option<&'static str>) -> (Value, Vec<String>) {
        let root = std::env::temp_dir().join(format!("ao-lado-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("LOG/QualityPDV_PAF")).unwrap();
        let log = root.join("LOG/QualityPDV_PAF/QualityPDV_PAF.log");
        std::fs::write(root.join("QualityPDV_PAF.exe"), "").unwrap();
        std::fs::write(&log, "2027-01-03 00:59:59.000 antes\r\n").unwrap();
        let path = format!("{}/QualityPDV_PAF.exe", root.display());
        let shy = Arc::new(Shy::opening(&[(1, path.as_str())]));
        let mut m = maintenance(name)
            .watching(Box::new(Posto(root.clone())))
            .restarting(shy.clone());
        let start = Instant::now();
        m.tick(&Api::new(&[quiet(false)]), start);
        let add = |from: u64, to: u64| {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
            for s in from..to {
                if let Some(line) = write(s) {
                    let (h, m, s) = (1 + s / 3_600, s / 60 % 60, s % 60);
                    writeln!(file, "2027-01-03 {h:02}:{m:02}:{s:02}.100 {line}\r").unwrap();
                }
            }
        };
        let mut second = 0;
        while second < 7_200 {
            add(second, second + 10);
            second += 10;
            m.tick(
                &Api::new(&[quiet(false)]),
                start + Duration::from_secs(second),
            );
        }
        let order = json!({ "id": "1", "kind": "restart-computer" });
        let go = json!({ "watched": false, "commands": [order] });
        let api = Api::new(&[go, quiet(false)]);
        for _ in 0..200 {
            add(second, second + 10);
            second += 10;
            m.tick(&api, start + Duration::from_secs(second));
            if let Some(done) = api.sent().iter().find_map(|s| s["results"].get(0)) {
                std::fs::remove_dir_all(&root).ok();
                return (done.clone(), shy.did());
            }
            // O aviso de cinco minutos passou sem ninguém mexer.
            shy.reply.lock().unwrap().get_or_insert(weekly::Reply::Go);
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("não respondeu");
    }
    const CLOCK: &str = "Tform_principal.tmrLogoffAutomaticoTimer";
    const SALE: &str = "impressao_nfce: Essa tela será fechada em 3 segundo(s)!!!";

    #[test]
    fn posto_parado_reinicia_escreva_ele_ou_nao() {
        let going = r#"{"state":"going","pdvClosed":true}"#;
        for (name, clock) in [("noite-calada", false), ("noite-relogio", true)] {
            let (done, did) = night(name, |_| clock.then_some(CLOCK));
            assert_eq!(done["output"], going, "{name}");
            assert_eq!(did, ["pede 1", "reinicia"], "{name}");
            // Vendeu, e já faz tempo.
            let (done, _) = night(&format!("{name}-cedo"), |s| match s {
                3_000 => Some(SALE),
                _ => clock.then_some(CLOCK),
            });
            assert_eq!(done["output"], going, "{name}, com venda cedo");
        }
        // Uma consulta que ninguém conhece, de cinco em cinco minutos, também é relógio.
        let (done, _) = night("noite-consulta", |s| {
            (s % 300 == 0).then_some("Consulta que ninguem conhece")
        });
        assert_eq!(done["output"], going);
    }

    #[test]
    fn venda_ha_pouco_impede_nos_dois_postos() {
        for (name, clock) in [("venda-calada", false), ("venda-relogio", true)] {
            let (done, did) = night(name, |s| match s {
                6_900 => Some(SALE),
                _ => clock.then_some(CLOCK),
            });
            assert_eq!(
                done["output"], r#"{"state":"busy","why":"selling"}"#,
                "{name}"
            );
            assert!(did.is_empty(), "{name}");
            // Com o aviso já na tela.
            let (done, did) = night(&format!("{name}-aviso"), |s| match s {
                7_205..=7_215 => Some(SALE),
                _ => clock.then_some(CLOCK),
            });
            assert_eq!(
                done["output"], r#"{"state":"busy","why":"selling"}"#,
                "{name}"
            );
            assert!(did.is_empty(), "{name}");
            // E o que não se reconhece, na dúvida, também.
            let (done, _) = night(&format!("{name}-duvida"), |s| match s {
                6_900 => Some("Alguma coisa nova"),
                _ => clock.then_some(CLOCK),
            });
            assert_eq!(
                done["output"], r#"{"state":"busy","why":"unsure"}"#,
                "{name}"
            );
        }
    }

    #[test]
    fn pdv_fechado_e_reinicio_segurado_pede_para_abrir() {
        let held = |name: &str, reopens: bool, in_use: bool| {
            let shy = Arc::new(Shy::opening(&[(1, PDV)]));
            shy.in_use.store(in_use, Ordering::Relaxed);
            let (_, mut m, at) = restart_on(name, quality(), &shy, weekly::Reply::Go, |_, _| {});
            if reopens {
                *shy.open.lock().unwrap() = Shy::opening(&[(9, PDV)]).open.into_inner().unwrap();
            }
            let mut turn = |minutes: u64| {
                let api = Api::new(&[quiet(false)]);
                m.tick(&api, at + Duration::from_secs(minutes * 60));
                shy.did().split_off(2)
            };
            (turn(2), turn(5), turn(11), turn(20))
        };
        let none = Vec::<String>::new();
        let told = vec!["desiste".to_owned(), "recado".to_owned()];
        assert_eq!(
            held("segurou", false, true),
            (none.clone(), told.clone(), told.clone(), told.clone())
        );
        // Alguém já abriu: não há o que pedir.
        let quit = vec!["desiste".to_owned()];
        assert_eq!(
            held("segurou-abriu", true, true),
            (none.clone(), quit.clone(), quit.clone(), quit)
        );
        // Ninguém dentro: está saindo, e o Windows pode demorar.
        assert_eq!(
            held("segurou-saindo", false, false),
            (none.clone(), none, told.clone(), told)
        );
    }

    /// A equipe mandou fechar o PDV travado.
    fn close_order(name: &str, root: PathBuf, shy: &Arc<Shy>) -> Value {
        let mut m = maintenance(name)
            .watching(Box::new(Posto(root)))
            .restarting(shy.clone());
        let order = json!({ "id": "1", "kind": "close-pdv" });
        let api = Api::new(&[
            json!({ "watched": false, "commands": [order] }),
            quiet(false),
        ]);
        m.tick(&api, Instant::now());
        api.sent()[1]["results"][0].clone()
    }

    #[test]
    fn fecha_o_pdv_travado_e_pede_para_abrir() {
        let others = (3, r"D:\Copia\QualityPDV_PAF.exe");
        let shy = Arc::new(Shy {
            stubborn: vec![1],
            ..Shy::opening(&[(1, PDV), others])
        });
        // Uma venda há pouco ou alguém vendo a tela não impedem: quem mandou sabe, e confirmou.
        shy.visited.store(true, Ordering::Relaxed);
        let done = close_order("fecha-pdv", quality(), &shy);
        assert_eq!(done["ok"], true);
        assert!(done["message"].as_str().unwrap().contains("abrirem"));
        assert_eq!(shy.did(), ["pede 1", "encerra 1", "recado"]);
        assert_eq!(shy.open.lock().unwrap().len(), 1);
    }

    #[test]
    fn sem_pdv_aberto_ou_preso_no_windows_diz_o_que_houve() {
        let shy = Arc::new(Shy::default());
        let done = close_order("fecha-nada", quality(), &shy);
        assert_eq!(done["ok"], false);
        assert!(done["message"]
            .as_str()
            .unwrap()
            .contains("não está aberto"));
        assert!(shy.did().is_empty());

        let shy = Arc::new(Shy {
            immortal: vec![1],
            ..Shy::opening(&[(1, PDV)])
        });
        let done = close_order("fecha-preso", quality(), &shy);
        assert_eq!(done["message"], "O PDV não fechou.");
        // Não se diz ao posto que fechou.
        assert_eq!(shy.did(), ["pede 1", "encerra 1"]);

        let done = close_order(
            "fecha-sem-posto",
            empty(),
            &Arc::new(Shy::opening(&[(1, PDV)])),
        );
        assert_eq!(done["ok"], false);
    }

    #[test]
    fn windows_que_recusa_depois_do_pdv_fechado_conta_os_dois() {
        let shy = Arc::new(Shy::opening(&[(1, PDV)]));
        shy.refuses.store(true, Ordering::Relaxed);
        let (done, ..) = restart_on("recusa", quality(), &shy, weekly::Reply::Go, |_, _| {});
        assert_eq!(done["output"], r#"{"state":"held"}"#);
        assert_eq!(shy.did(), ["pede 1", "reinicia", "recado"]);
        // Sem PDV aberto, é só a recusa.
        let shy = Arc::new(Shy::default());
        shy.refuses.store(true, Ordering::Relaxed);
        let (done, ..) = restart_on("recusa-so", quality(), &shy, weekly::Reply::Go, |_, _| {});
        assert_eq!(done["ok"], false);
        assert_eq!(shy.did(), ["reinicia"]);
    }

    #[test]
    fn programa_recem_aberto_ainda_nao_sabe_se_vende() {
        let mut m = maintenance("semana-cedo")
            .watching(Box::new(Posto(empty())))
            .restarting(Arc::new(Shy::default()));
        let order = json!({ "id": "1", "kind": "restart-computer" });
        let go = json!({ "watched": false, "commands": [order] });
        let api = Api::new(&[go.clone(), quiet(false)]);
        m.tick(&api, Instant::now());
        let output = &api.sent()[1]["results"][0]["output"];
        assert_eq!(output, r#"{"state":"busy","why":"unsure"}"#);
        // Linux, ou programa sem isto.
        let mut other = maintenance("semana-linux").watching(Box::new(Posto(empty())));
        let start = Instant::now();
        other.tick(&Api::new(&[quiet(false)]), start);
        let api = Api::new(&[go, quiet(false)]);
        other.tick(&api, start + CALM);
        assert_eq!(api.sent()[1]["results"][0]["ok"], false);
    }

    #[test]
    fn uma_leitura_por_vez_e_parar_chega_nela() {
        let mut m = maintenance("automacao-parar").watching(Box::new(Posto(std::env::temp_dir())));
        let start = Instant::now();
        // A primeira volta é a que reconhece o registro deste computador.
        m.tick(&Api::new(&[quiet(false)]), start);
        let (send, answer) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        m.reading = Some(Reading {
            command_id: "1".into(),
            stop: stop.clone(),
            answer,
        });
        let api = Api::new(&[
            json!({ "watched": false, "commands": [
                { "id": "2", "kind": "read-automation-log", "day": "1970-01-01", "pump": "" },
                { "id": "3", "kind": "stop-automation-log" },
            ]}),
            quiet(false),
        ]);
        m.tick(&api, start + IDLE);
        let results = api.sent()[1]["results"].clone();
        assert_eq!(
            (&results[0]["ok"], &results[1]["ok"]),
            (&json!(false), &json!(true))
        );
        assert!(stop.load(Ordering::Relaxed));
        send.send(Err(automation_log::STOPPED.into())).unwrap();
        m.tick(&api, start + IDLE * 2);
        assert_eq!(
            api.sent()[2]["results"][0]["message"],
            automation_log::STOPPED
        );
        assert!(m.reading.is_none());
    }

    #[test]
    fn acerta_a_hora_do_posto_e_conta_quanto_estava_errada() {
        // Dois minutos atrasado.
        let answer = json!({ "watched": false, "commands": [], "now": 1_120_000 });
        let api = Api::new(&[answer.clone()]);
        let mut m = maintenance("hora").watching(Box::new(Posto(std::env::temp_dir())));
        let start = Instant::now();
        for turn in 0..4 {
            m.tick(&api, start + IDLE * turn);
        }
        assert_eq!(m.machine.moved.len(), 1, "acertou uma vez, e ficou certo");
        assert!((m.machine.moved[0] - 120_000).abs() < 1_000);
        let clock = &api.sent()[2]["clock"];
        assert_eq!(
            (clock["aheadSeconds"].as_i64(), clock["ok"].as_bool()),
            (Some(-120), Some(true))
        );
        assert!(api.sent()[3].get("clock").is_none(), "conta uma vez só");

        // Computador que não é de posto não tem o relógio mexido.
        let api = Api::new(&[answer]);
        let mut other = maintenance("hora-outro");
        for turn in 0..4 {
            other.tick(&api, start + IDLE * turn);
        }
        assert!(other.machine.moved.is_empty());
    }

    #[test]
    fn sem_a_api_por_muito_tempo_pede_a_hora_ao_windows() {
        let api = Api::new(&[Value::Null]);
        let mut m = maintenance("data").watching(Box::new(Posto(std::env::temp_dir())));
        let start = Instant::now();
        for turn in 0..=20 {
            m.tick(&api, start + RETRY * turn);
        }
        assert_eq!(m.machine.asked_time, 1);
    }

    #[test]
    fn cumpre_a_ordem_e_responde_na_hora() {
        let order =
            |id: &str, kind: &str, key: &str| json!({ "id": id, "kind": kind, "programKey": key });
        let api = Api::new(&[
            json!({ "watched": false, "commands": [
                order("1", "end-program", "chrome"),
                order("2", "end-program", "sistema"),
                order("3", "format-disk", ""),
            ]}),
            quiet(false),
        ]);
        let mut m = maintenance("ordem");
        m.tick(&api, Instant::now());
        assert_eq!(m.machine.ended, ["chrome", "sistema"]);
        let results = api.sent()[1]["results"].clone();
        assert_eq!(
            results[0],
            json!({ "commandId": "1", "ok": true, "message": "" })
        );
        assert_eq!(results[1]["message"], "É do sistema.");
        assert_eq!(results[2]["ok"], false);
    }

    struct Calm;
    impl repair::Fixer for Calm {
        fn state(&mut self) -> Option<repair::State> {
            Some(repair::State {
                offset: Some(-180),
                time_source: "NTP".into(),
                time_start: Some(3),
                ..repair::State::default()
            })
        }
        fn cut_by_private(&mut self) -> Option<Vec<String>> {
            Some(vec![])
        }
        fn act(&mut self, act: &repair::Act) {
            panic!("não era para mudar nada: {act:?}");
        }
    }

    #[test]
    fn conserta_pelo_nome_e_conta_o_que_houve() {
        let fix =
            |id: &str, repair: Value| json!({ "id": id, "kind": "prepare-fix", "repair": repair });
        let orders = json!({ "watched": false, "commands": [
            fix("1", json!({ "fix": "clock", "zone": "brasilia", "sure": true })),
            fix("2", json!({ "fix": "formatar" })),
        ] });
        let api = Api::new(&[orders, quiet(false)]);
        let mut pc = maintenance("conserto").repairing(Box::new(Calm));
        pc.tick(&api, Instant::now());
        let results = api.sent()[1]["results"].clone();
        assert_eq!(results[0]["ok"], true);
        assert_eq!(results[0]["message"], "Já estava certo");
        // O que falha não impede o seguinte, e nome estranho não faz nada.
        assert_eq!(results[1]["ok"], false);
    }

    /// Um Windows com fuso, ponteiro e hora automática.
    #[derive(Default)]
    struct Wall {
        /// Quanto a hora de Greenwich daqui está adiantada.
        ahead: i64,
        state: repair::State,
        refuses: bool,
        /// Depois de pedido, não responde mais.
        mute: bool,
        acts: usize,
        /// Toda hora de parede por que se passou.
        walls: Vec<i64>,
        asked: usize,
    }
    #[derive(Clone, Default)]
    struct Windows(Arc<std::sync::Mutex<Wall>>);

    const NOW: i64 = 1_800_000_000_000;
    const HOUR: i64 = 3_600_000;

    impl Windows {
        fn new(offset: i32, ahead: i64) -> Self {
            let pc = Self::default();
            pc.set(|w| {
                w.ahead = ahead;
                w.state = repair::State {
                    zone: "o de antes".into(),
                    offset: Some(offset),
                    time_source: "NTP".into(),
                    time_server: "time.windows.com".into(),
                    time_start: Some(3),
                    folder: true,
                    ..repair::State::default()
                };
            });
            pc
        }
        fn set<T>(&self, change: impl FnOnce(&mut Wall) -> T) -> T {
            change(&mut self.0.lock().unwrap())
        }
        fn offset(&self) -> i32 {
            self.set(|w| w.state.offset.unwrap())
        }
        /// Quantos minutos a hora da parede está longe de Greenwich.
        fn wall(&self) -> i64 {
            self.set(|w| w.wall())
        }
    }
    impl Wall {
        fn wall(&self) -> i64 {
            (self.ahead + 30_000).div_euclid(60_000) + i64::from(self.state.offset.unwrap())
        }
    }
    impl Machine for Windows {
        fn details(&mut self) -> Details {
            Fake::default().details()
        }
        fn usage(&mut self) -> Usage {
            Fake::default().usage()
        }
        fn end_program(&mut self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn time(&self) -> i64 {
            NOW + self.set(|w| w.ahead)
        }
        fn utc_offset(&self) -> i64 {
            i64::from(self.offset()) * 60
        }
        fn zone(&self) -> String {
            self.set(|w| w.state.zone.clone())
        }
        fn is_automatic(&self) -> Option<bool> {
            self.set(|w| Some(w.state.time_source != "NoSync" && w.state.time_start != Some(4)))
        }
        fn move_clock(&mut self, milliseconds: i64) -> Result<(), String> {
            self.set(|w| {
                if w.refuses {
                    return Err("O Windows não deixou acertar a hora.".into());
                }
                w.ahead += milliseconds;
                w.walls.push(w.wall());
                Ok(())
            })
        }
        fn ask_time(&mut self) {
            self.set(|w| w.asked += 1);
        }
    }
    impl repair::Fixer for Windows {
        fn state(&mut self) -> Option<repair::State> {
            self.set(|w| (!w.mute || w.acts == 0).then(|| w.state.clone()))
        }
        fn cut_by_private(&mut self) -> Option<Vec<String>> {
            None
        }
        fn act(&mut self, act: &repair::Act) {
            use repair::Act;
            self.set(|w| {
                w.acts += 1;
                if w.refuses {
                    return;
                }
                if let Act::ZoneAndClock { milliseconds, .. } = act {
                    w.ahead += milliseconds;
                }
                match act {
                    Act::Zone(zone) | Act::ZoneAndClock { zone, .. } => {
                        w.state.offset = Some(match zone.as_str() {
                            "SA Eastern Standard Time" => -180,
                            "SA Western Standard Time" => -240,
                            _ => -60,
                        });
                        w.state.zone = zone.clone();
                    }
                    Act::Time {
                        source, enabled, ..
                    } => {
                        w.state.time_source = source.clone().unwrap_or("NTP".into());
                        w.state.time_start = Some(if *enabled == Some(false) { 4 } else { 3 });
                    }
                    _ => {}
                }
                w.walls.push(w.wall());
            });
        }
        fn breath(&self) -> Duration {
            Duration::ZERO
        }
    }

    struct Desk {
        m: Maintenance<Windows>,
        pc: Windows,
        at: Instant,
    }
    impl Desk {
        fn new(name: &str, pc: Windows) -> Self {
            let path = maintenance(name).path;
            std::fs::remove_file(path.with_file_name("consertos.json")).ok();
            let m = Maintenance::new(path, pc.clone())
                .watching(Box::new(Posto(std::env::temp_dir())))
                .repairing(Box::new(pc.clone()));
            Self {
                m,
                pc,
                at: Instant::now(),
            }
        }
        /// Tantas voltas, e o que foi contado à API.
        fn turns(&mut self, count: usize, zone: Value, commands: Value) -> Vec<Value> {
            let mut first = json!({ "watched": false, "commands": commands, "now": NOW });
            if !zone.is_null() {
                first["zone"] = zone;
            }
            let mut then = first.clone();
            then["commands"] = json!([]);
            let api = Api::new(&[first, then]);
            for _ in 0..count {
                self.at += IDLE;
                self.m.tick(&api, self.at);
            }
            api.sent()
        }
    }
    fn told<'a>(sent: &'a [Value], what: &str) -> Vec<&'a Value> {
        sent.iter().filter_map(|s| s.get(what)).collect()
    }
    fn guess() -> Value {
        json!({ "offset": -180, "sure": false })
    }

    #[test]
    fn ponteiro_compensado_a_mao_a_hora_da_parede_nem_muda() {
        // Windows em -04:00, e alguém adiantou o ponteiro: a parede está certa.
        let mut desk = Desk::new("parede", Windows::new(-240, HOUR));
        let sent = desk.turns(5, guess(), json!([]));
        assert_eq!((desk.pc.offset(), desk.pc.wall()), (-180, -180));
        desk.pc.set(|w| {
            assert_eq!(w.walls, [-180], "nunca passou por outra hora");
            assert!(w.ahead.abs() < 1_000);
        });
        let zone = told(&sent, "zone");
        assert_eq!(zone.len(), 1, "conta uma vez só");
        assert_eq!(
            *zone[0],
            json!({ "from": -240, "to": -180, "automatic": false, "ok": true, "message": "" })
        );
        assert!(told(&sent, "clock").is_empty());
        assert_eq!(sent[4]["hour"], "right");
    }

    #[test]
    fn primeira_vez_so_anota_e_resposta_lenta_nao_conta() {
        let mut desk = Desk::new("lenta", Windows::new(-240, HOUR));
        desk.turns(1, guess(), json!([]));
        assert_eq!(desk.pc.set(|w| w.acts), 0);
        let expected = Some(Expected {
            offset: Some(-180),
            sure: true,
        });
        let now = desk.at;
        for _ in 0..3 {
            desk.m.keep_time(expected, NOW + HOUR, NOW, SLOW * 2, now);
        }
        assert_eq!(desk.pc.set(|w| (w.acts, w.walls.len())), (0, 0));
        desk.turns(1, guess(), json!([]));
        assert_eq!(desk.pc.offset(), -180);
    }

    #[test]
    fn horario_de_verao_velho_sai() {
        let pc = Windows::new(-120, 0);
        pc.set(|w| w.state.zone = "E. South America Standard Time".into());
        let mut desk = Desk::new("verao", pc);
        desk.turns(3, guess(), json!([]));
        assert_eq!((desk.pc.offset(), desk.pc.wall()), (-180, -180));
    }

    #[test]
    fn posto_em_outro_fuso_nao_e_mexido_sem_alguem_dizer() {
        let mut desk = Desk::new("cuiaba", Windows::new(-240, 0));
        let sent = desk.turns(4, guess(), json!([]));
        assert_eq!(desk.pc.set(|w| w.acts), 0);
        assert!(sent[1].get("hour").is_none(), "a primeira vez não avisa");
        assert_eq!(sent[3]["hour"], "doubt");
        let sure = json!({ "offset": -240, "sure": true });
        let sent = desk.turns(3, sure, json!([]));
        assert_eq!(sent[2]["hour"], "right");
        assert_eq!(desk.pc.set(|w| w.acts), 0);
        // A hora errada de verdade continua sendo acertada lá.
        desk.pc.set(|w| w.ahead = -120_000);
        desk.turns(3, guess(), json!([]));
        assert!(desk.pc.set(|w| w.ahead).abs() < 1_000);
    }

    #[test]
    fn na_duvida_a_hora_da_parede_fica_ate_sem_rede() {
        let mut desk = Desk::new("duvida", Windows::new(-180, -HOUR));
        desk.turns(4, guess(), json!([]));
        assert_eq!(desk.pc.wall(), -240);
        let api = Api::new(&[Value::Null]);
        for _ in 0..30 {
            desk.at += RETRY;
            desk.m.tick(&api, desk.at);
        }
        assert_eq!(desk.pc.set(|w| w.asked), 0);
    }

    #[test]
    fn recusado_conta_uma_vez_e_tenta_de_novo_depois_de_uma_hora() {
        let pc = Windows::new(-240, HOUR);
        pc.set(|w| w.refuses = true);
        let mut desk = Desk::new("recusado", pc);
        let sent = desk.turns(20, guess(), json!([]));
        assert_eq!(desk.pc.set(|w| w.acts), 1);
        assert_eq!(desk.pc.wall(), -180, "a parede continua certa");
        let zone = told(&sent, "zone");
        assert_eq!((zone.len(), &zone[0]["ok"]), (1, &json!(false)));
        assert_eq!(sent[19]["hour"], "zone");
        desk.at += Duration::from_secs(60 * 60);
        let sent = desk.turns(3, guess(), json!([]));
        assert_eq!(desk.pc.set(|w| w.acts), 2);
        assert!(told(&sent, "zone").is_empty(), "não repete no histórico");
        desk.pc.set(|w| w.refuses = false);
        desk.at += Duration::from_secs(60 * 60);
        let sent = desk.turns(4, guess(), json!([]));
        assert_eq!(desk.pc.offset(), -180);
        assert_eq!(sent[3]["hour"], "right");
    }

    #[test]
    fn com_quem_voltou_nao_se_insiste() {
        let sure = json!({ "offset": -180, "sure": true });
        let back = json!([{ "id": "1", "kind": "prepare-fix",
            "repair": { "fix": "clock", "undo": true, "sure": true } }]);
        let mut desk = Desk::new("voltou", Windows::new(-240, 0));
        desk.turns(3, sure.clone(), json!([]));
        assert_eq!(desk.pc.offset(), -180);
        desk.turns(1, sure.clone(), back);
        assert_eq!(desk.pc.set(|w| w.state.zone.clone()), "o de antes");
        desk.at += Duration::from_secs(3 * 60 * 60);
        desk.turns(5, sure.clone(), json!([]));
        assert_eq!(desk.pc.set(|w| w.state.zone.clone()), "o de antes");

        // Pelo próprio Windows, sem passar pelo Preparar.
        let mut desk = Desk::new("voltou-windows", Windows::new(-240, 0));
        desk.turns(3, sure.clone(), json!([]));
        desk.pc.set(|w| {
            w.state.zone = "Central Brazilian Standard Time".into();
            w.state.offset = Some(-240);
        });
        desk.at += Duration::from_secs(3 * 60 * 60);
        let sent = desk.turns(5, sure.clone(), json!([]));
        assert_eq!(desk.pc.offset(), -240);
        assert_eq!(sent[4]["hour"], "right");
        // Escolheu de novo no Preparar: volta a valer.
        let choose = json!([{ "id": "2", "kind": "prepare-fix",
            "repair": { "fix": "clock", "zone": "brasilia", "sure": true } }]);
        desk.turns(1, sure, choose);
        assert_eq!(desk.pc.offset(), -180);
    }

    #[test]
    fn windows_que_nao_respondeu_depois_nao_e_gente_voltando() {
        let pc = Windows::new(-240, HOUR);
        pc.set(|w| (w.refuses, w.mute) = (true, true));
        let mut desk = Desk::new("mudo", pc);
        desk.turns(3, guess(), json!([]));
        assert_eq!(desk.pc.offset(), -240);
        desk.pc.set(|w| (w.refuses, w.mute) = (false, false));
        desk.at += Duration::from_secs(60 * 60);
        desk.turns(3, guess(), json!([]));
        assert_eq!((desk.pc.offset(), desk.pc.wall()), (-180, -180));
    }

    #[test]
    fn religa_a_hora_automatica_uma_vez_e_respeita_quem_desligou() {
        let pc = Windows::new(-180, 0);
        pc.set(|w| w.state.time_start = Some(4));
        let mut desk = Desk::new("automatica", pc);
        let sent = desk.turns(4, guess(), json!([]));
        assert_eq!(desk.pc.is_automatic(), Some(true));
        let zone = told(&sent, "zone");
        assert_eq!(
            (zone.len(), &zone[0]["automatic"], &zone[0]["ok"]),
            (1, &json!(true), &json!(true))
        );
        desk.pc.set(|w| w.state.time_source = "NoSync".into());
        desk.at += Duration::from_secs(3 * 60 * 60);
        let sent = desk.turns(4, guess(), json!([]));
        assert_eq!(desk.pc.is_automatic(), Some(false));
        assert_eq!(sent[3]["hour"], "right");
    }

    #[test]
    fn api_antiga_so_cuida_da_hora() {
        let pc = Windows::new(-480, -120_000);
        pc.set(|w| w.state.time_start = Some(4));
        let mut desk = Desk::new("api-antiga", pc);
        let sent = desk.turns(5, Value::Null, json!([]));
        assert_eq!((desk.pc.offset(), desk.pc.set(|w| w.acts)), (-480, 0));
        assert!(desk.pc.set(|w| w.ahead).abs() < 1_000);
        assert!(told(&sent, "zone").is_empty() && told(&sent, "hour").is_empty());
    }

    #[test]
    fn sem_rede_a_resposta_espera_e_a_ordem_nao_roda_duas_vezes() {
        let api = Api::new(&[
            json!({ "watched": false, "commands": [
                { "id": "1", "kind": "end-program", "programKey": "chrome" }
            ]}),
            Value::Null,
            quiet(false),
        ]);
        let mut m = maintenance("rede");
        let start = Instant::now();
        m.tick(&api, start);
        m.tick(&api, start + IDLE);
        assert_eq!(m.machine.ended.len(), 1);
        assert_eq!(api.sent()[2]["results"][0]["commandId"], "1");
        m.tick(&api, start + IDLE + IDLE);
        assert_eq!(api.sent()[3]["results"], json!([]));
    }

    fn closing(id: &str) -> Value {
        json!({ "id": id, "kind": "end-program", "programKey": id })
    }

    #[test]
    fn a_campainha_busca_a_ordem_sem_mudar_a_hora_do_vigia() {
        let api = Api::new(&[
            quiet(false),
            json!({ "watched": false, "commands": [closing("a")] }),
            json!({ "watched": false, "commands": [closing("b"), closing("c")] }),
            quiet(false),
        ]);
        let bell = Bell::default();
        let mut m = maintenance("campainha").called_by(bell.clone());
        let start = Instant::now();
        let at = |second| start + Duration::from_secs(second);
        m.tick(&api, at(0));
        m.tick(&api, at(3));
        assert_eq!(api.sent().len(), 1, "ninguém chamou");
        bell.ring();
        m.tick(&api, at(4));
        // Uma ordem emenda na outra, na conversa que entrega a resposta.
        assert_eq!(m.machine.ended, ["a", "b", "c"]);
        let sent = api.sent();
        assert_eq!(sent.len(), 4);
        assert_eq!(sent[1], json!({ "results": [], "takes": true }));
        assert_eq!(sent[2]["results"][0]["commandId"], "a");
        assert_eq!(sent[3]["results"][1]["commandId"], "c");
        m.tick(&api, at(9));
        assert_eq!(
            api.sent().len(),
            4,
            "a volta do vigia continua aos dez segundos"
        );
        m.tick(&api, at(10));
        let whole = &api.sent()[4];
        assert!(whole.get("takes").is_none() && whole["results"] == json!([]));
    }

    #[test]
    fn a_leitura_que_terminou_nao_espera_a_proxima_volta() {
        let root = std::env::temp_dir().join(format!("ao-lado-m-{}-toca", std::process::id()));
        let folder = root.join("LOG").join("webPostoLeituraAutomacao");
        std::fs::create_dir_all(&folder).unwrap();
        let line = "1970-01-01 00:10:00.000 Lendo\n";
        std::fs::write(folder.join("webPostoLeituraAutomacao.log"), line).unwrap();
        let bell = Bell::default();
        let mut m = maintenance("toca")
            .watching(Box::new(Posto(root)))
            .called_by(bell.clone());
        m.machine.time = Some(9 * 3_600_000);
        let api = Api::new(&[
            json!({ "watched": false, "commands": [
                { "id": "1", "kind": "read-automation-log", "day": "1970-01-01", "pump": "" }
            ]}),
            quiet(false),
        ]);
        let start = Instant::now();
        m.tick(&api, start);
        bell.rest(Duration::from_secs(20));
        m.tick(&api, start + Duration::from_secs(1));
        let told = &api.sent()[1]["results"][0];
        assert_eq!(
            (&told["commandId"], &told["ok"]),
            (&json!("1"), &json!(true))
        );
    }

    #[test]
    fn a_rede_que_voltou_encurta_a_folga() {
        let api = Api::new(&[Value::Null, quiet(false)]);
        let bell = Bell::default();
        let mut m = maintenance("voltou").called_by(bell.clone());
        let start = Instant::now();
        m.tick(&api, start);
        bell.ring();
        m.tick(&api, start + Duration::from_secs(5));
        m.tick(&api, start + Duration::from_secs(6));
        assert_eq!(api.sent().len(), 3);
        assert!(api.sent()[2].get("details").is_some(), "a volta inteira");
    }
}
