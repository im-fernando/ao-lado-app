//! O que este computador conta de si, e as ordens que cumpre, sem ninguém abrir a tela.
//!
//! Medir custa: o uso só sai daqui enquanto a API disser que alguém está olhando.

use crate::{
    automation_log::{self, Ask, Clock, Limits},
    brand::{Brand, Shelf},
    clock::Watchmaker,
    database::Script,
    device::{self, Enrollment, Registration},
    files, hub_cards, prepare, printer,
    protocol::{device_request, Transport},
    repair,
    station::{Orders, Report, Station, Watcher},
    tune::{self, Tuner},
    update::{Installer, Offer, Updates},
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
    /// A versão da marca que já está aqui.
    #[serde(skip_serializing_if = "Option::is_none")]
    brand: Option<String>,
    results: &'a [Outcome],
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
    #[serde(default)]
    brand: Option<Brand>,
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
    /// O dia e o bico para comparar com a automação.
    #[serde(default)]
    day: String,
    #[serde(default)]
    pump: String,
}

/// Uma leitura do registro da automação, na linha dela: leva até um minuto, e o vigia não espera.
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
    watchmaker: Watchmaker,
    clock: Option<ClockFix>,
    /// Desde quando a API não responde.
    silent_since: Option<Instant>,
    reading: Option<Reading>,
}

impl<M: Machine> Maintenance<M> {
    pub fn new(path: PathBuf, machine: M) -> Self {
        Self {
            path,
            machine,
            next: None,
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
            watchmaker: Watchmaker::default(),
            clock: None,
            silent_since: None,
            reading: None,
        }
    }

    /// Posto com webPosto: o vigia dá uma volta junto com cada conversa com a API.
    pub fn watching(mut self, station: Box<dyn Station>) -> Self {
        self.watcher = Some(Watcher::new(station));
        self
    }

    /// Programa com janela para mostrar a marca da empresa.
    pub fn branded(mut self, path: PathBuf) -> Self {
        self.brand = Some(Shelf::new(path));
        self
    }

    /// Sistema em que dá para limpar e escolher o que liga junto.
    pub fn printing(mut self, printers: Box<dyn printer::Printers>) -> Self {
        // A entrada de antes de cada conserto fica junto do registro deste computador.
        let memory = self.path.with_file_name("impressoras.json");
        self.printers = Some(printer::Desk::new(printers, memory));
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

    /// Chame a cada segundo, numa linha só para isto: medir e esperar a rede demoram.
    pub fn tick(&mut self, transport: &impl Transport, now: Instant) {
        if self.next.is_some_and(|at| now < at) {
            return;
        }
        let Enrollment::Registered(registration) = device::load(&self.path) else {
            return;
        };
        if self.computer_id != registration.computer_id {
            // Outro registro: o retrato e as respostas eram do anterior.
            self.computer_id = registration.computer_id.clone();
            self.details_at = None;
            self.results.clear();
            self.reading = None;
        }
        let wait = match self.sync(transport, &registration, now) {
            Some(_) if self.fast => FAST,
            Some(true) => WATCHED,
            Some(false) if self.watcher.as_ref().is_some_and(Watcher::is_followed) => WATCHED,
            Some(false) => IDLE,
            None => RETRY,
        };
        if wait == RETRY && self.watcher.is_some() {
            let since = *self.silent_since.get_or_insert(now);
            if now.duration_since(since) >= LOST {
                self.machine.ask_time();
                self.silent_since = Some(now + ASK_TIME_EVERY);
            }
        } else {
            self.silent_since = None;
        }
        self.next = Some(now + wait);
    }

    /// `None` = não deu para falar com a API.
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
        let body = Sync {
            details: due.then(|| self.machine.details()),
            usage: self.watched.then(|| self.machine.usage()),
            station: self.watcher.as_mut().and_then(|w| w.look(now)),
            build: self.updates.as_ref().and_then(Updates::build),
            update_error: self.updates.as_ref().and_then(Updates::error),
            clock: self.clock.as_ref(),
            brand: self
                .brand
                .as_mut()
                .map(|shelf| shelf.version(&registration.computer_id)),
            results: &self.results,
        };
        let posto = body.station.is_some();
        let (local, asked) = (self.machine.time(), Instant::now());
        let answer = self.ask(transport, registration, &body)?;
        let took = asked.elapsed();
        self.clock = None;
        if let Some(server) = answer.now.filter(|_| posto) {
            // A hora daqui na volta: a de antes do pedido, mais o que ele levou.
            let local = local + took.as_millis() as i64;
            let server = server + took.as_millis() as i64 / 2;
            self.set_clock(local, server, took, now);
        }
        if let Some((shelf, brand)) = self.brand.as_mut().zip(answer.brand) {
            // Não gravou: a versão continua a antiga, e na próxima volta ela vem de novo.
            shelf.keep(&registration.computer_id, brand).ok();
        }
        if let Some((watcher, orders)) = self.watcher.as_mut().zip(answer.station) {
            watcher.delivered(orders);
        }
        if due {
            self.details_at = Some(now);
        }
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
        for command in answer.commands {
            if command.kind == "read-automation-log" {
                let id = command.id.clone();
                if let Err(message) = self.start_reading(command) {
                    self.results.push(Outcome {
                        command_id: id,
                        ok: false,
                        message,
                        output: None,
                    });
                }
                continue;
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
                "run-sql" => match &mut self.watcher {
                    Some(watcher) => watcher
                        .run_sql(
                            &Script {
                                sql: &command.sql,
                                user: &command.user,
                                password: &command.password,
                                database: &command.database,
                                rows: command.rows,
                            },
                            command.pause,
                        )
                        .map(Some),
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
        if !self.results.is_empty() {
            // A pessoa está esperando: responde já, e o que sobrar vai na próxima volta.
            let body = Sync {
                usage: self.watched.then(|| self.machine.usage()),
                results: &self.results,
                ..Sync::default()
            };
            if self.ask(transport, registration, &body).is_some() {
                self.results.clear();
            }
        }
        // Por último: dando certo, este processo é encerrado.
        if let Some((updates, offer)) = self.updates.as_mut().zip(answer.update) {
            let device = format!("Device {}", registration.device_token);
            updates.offered(&registration.api, &device, &offer, now);
        }
        Some(self.watched)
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
        std::thread::Builder::new()
            .name("leitura-da-automacao".to_owned())
            .spawn(move || {
                let found = automation_log::read(&folder, &ask, clock, &Limits::default(), &flag);
                let text = found.and_then(|f| serde_json::to_string(&f).map_err(|e| e.to_string()));
                // Ninguém mais esperando: a resposta se perde com a linha.
                send.send(text).ok();
            })
            .map_err(|_| "Não deu para começar a leitura.".to_owned())?;
        self.reading = Some(Reading {
            command_id: command.id,
            stop,
            answer,
        });
        Ok(())
    }

    fn collect_reading(&mut self) {
        let Some(reading) = &self.reading else {
            return;
        };
        let done = match reading.answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("A leitura parou no meio.".to_owned()),
            Ok(done) => done,
        };
        let (output, message) = match done {
            Ok(text) => (Some(text), String::new()),
            Err(message) => (None, message),
        };
        self.results.push(Outcome {
            command_id: reading.command_id.clone(),
            ok: output.is_some(),
            message,
            output,
        });
        self.reading = None;
    }

    fn prepare(&mut self, order: &prepare::Order) -> Result<String, String> {
        let surveyor = self.surveyor.as_mut().ok_or(ONLY_WINDOWS)?;
        let drives = self.tuner.as_mut().map_or(vec![], |t| t.drives());
        let printers = self.printers.as_mut().and_then(|desk| desk.look().ok());
        let mut look = prepare::look(surveyor.as_mut(), order, drives, printers)?;
        if let Some(bench) = &mut self.bench {
            look.undo = bench.undoable();
            look.chosen = bench.chosen_offset();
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

    /// Um posto em que nada importa, a não ser que é um posto.
    struct Posto(PathBuf);
    impl Station for Posto {
        fn root(&self) -> Option<PathBuf> {
            Some(self.0.clone())
        }
        fn service(&mut self, _: &Part) -> Service {
            Service {
                state: State::Missing,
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
}
