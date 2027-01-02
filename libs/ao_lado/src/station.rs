//! O vigia do webPosto: o que roda, o que os registros dizem, e quando ligar de novo.
//!
//! Os registros têm nota e dado de cliente. São lidos aqui, e só sai o que o catálogo reconhece.
//! Quem acompanha ao vivo recebe a linha com senha, certificado, CPF e cartão cobertos.

use crate::{
    activity::{Activity, Desk, Sign},
    automation_log,
    command::{self, Command},
    copies,
    database::{self, Postgres, Script},
    door::{Doors, Opening},
    emitter::{Emitter, Emitters},
    files::{shown, Group, Shortcuts},
    gauge::{Gauge, Gauged},
    log_files,
    pay::{self, Antivirus, Firewall, Listener},
    pdv_config::{self, PdvConfig},
    pdv_load::{Load, Loads, Told},
    weekly::is_pdv,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// Computador de posto costuma ser fraco: numa volta, no máximo isto por registro.
const MAX_READ: u64 = 512 * 1024;
const MAX_LINE: usize = 4_000;
const MAX_FINDINGS: usize = 40;
const MAX_LIVE: usize = 300;
/// O que já estava escrito quando alguém abre: umas mil linhas curtas.
const RECENT: u64 = 128 * 1024;

/// Parado por menos que isto pode ser alguém reiniciando, ou o Windows ainda ligando.
const GRACE: Duration = Duration::from_secs(60);
/// "Iniciando" por mais que isto não termina mais.
const STUCK: Duration = Duration::from_secs(90);
const ATTEMPTS: usize = 3;
/// Cabem nela três tentativas do que só se percebe travado depois de dez minutos calado.
const WINDOW: Duration = Duration::from_secs(60 * 60);

pub enum Log {
    File(&'static str),
    /// Pastas de ano, mês e dia, e um arquivo por hora.
    ByDay(&'static str),
    /// Conforme a versão do programa, um destes. O que sobrou do outro não atrapalha.
    AnyOf(&'static [Log]),
    None,
}

pub struct Part {
    pub key: &'static str,
    /// Um deles é o programa do serviço.
    pub programs: &'static [&'static str],
    pub log: Log,
    /// O PDV é aberto por gente, e o banco não se mata: estes o vigia só olha.
    pub guarded: bool,
    /// Rodando e calado por mais que isto é programa travado. Medido em posto funcionando, com
    /// folga: a leitura das bombas escreve toda hora, e o fiscal passa a madrugada em silêncio.
    pub silence: Option<Duration>,
}

/// O medidor de tanque. Servidor antigo recusa o relatório inteiro se aparecer uma parte que ele não
/// conhece: esta só vai depois de ele dizer que a entende.
pub const GAUGE: &str = "gauge";

/// A baixa automática, que emite sozinha a nota do abastecimento que ninguém finalizou. Vale para ela
/// o mesmo cuidado com servidor antigo.
///
/// Parada pode ser escolha do posto, e ligá-la emitiria nota: daqui, só se olha.
pub const AUTOSALE: &str = "autosale";

pub const PARTS: [Part; 8] = [
    Part {
        key: "pumps",
        programs: &["webpostoleituraautomacao.exe"],
        log: Log::AnyOf(&[
            Log::File(r"LOG\webPostoLeituraAutomacao\webPostoLeituraAutomacao.log"),
            Log::ByDay(automation_log::FOLDER),
        ]),
        guarded: true,
        silence: Some(Duration::from_secs(5 * 60)),
    },
    Part {
        key: "cloud",
        programs: &["integrawebservice.exe"],
        log: Log::ByDay(r"LOG\Integra"),
        guarded: true,
        silence: Some(Duration::from_secs(10 * 60)),
    },
    Part {
        key: "fiscal",
        programs: &["webpostofiscalserver.exe"],
        log: Log::File(r"LOG\webPostoFiscalServer\webPostoFiscalServer.log"),
        guarded: true,
        silence: None,
    },
    Part {
        key: "pay",
        programs: &["webpostopaysw.exe"],
        log: Log::File(r"LOG\webPostoPayServer\spring.log"),
        guarded: true,
        silence: None,
    },
    Part {
        key: GAUGE,
        programs: &["pulserweb.exe"],
        log: Log::File(r"LOG\PulserWeb\PulserWeb.log"),
        guarded: true,
        // Escreve a cada segundo no único posto em que se viu, e o intervalo é configurável: folga.
        silence: Some(Duration::from_secs(10 * 60)),
    },
    Part {
        key: AUTOSALE,
        programs: &["webpostobaixaautomatica.exe"],
        log: Log::None,
        guarded: false,
        silence: None,
    },
    Part {
        key: "pdv",
        programs: &["qualitypdv_paf.exe"],
        log: Log::File(r"LOG\QualityPDV_PAF\QualityPDV_PAF.log"),
        guarded: false,
        silence: None,
    },
    Part {
        key: "database",
        programs: &["pg_ctl.exe", "postgres.exe"],
        log: Log::None,
        guarded: false,
        silence: None,
    },
];

pub fn part(key: &str) -> Option<&'static Part> {
    PARTS.iter().find(|p| p.key == key)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Running,
    Starting,
    Stopping,
    Stopped,
    /// Este posto não tem.
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Service {
    pub state: State,
    /// Liga com o Windows. Os outros ficam parados porque alguém quis.
    pub automatic: bool,
}

/// O Windows por baixo.
pub trait Station {
    /// A pasta do webPosto, se este computador tem um.
    fn root(&self) -> Option<PathBuf>;
    fn service(&mut self, part: &Part) -> Service;
    fn start(&mut self, part: &Part) -> Result<(), String>;
    /// Mata o processo do serviço e os que ele abriu.
    fn kill(&mut self, part: &Part) -> Result<(), String>;
    /// O atualizador da Quality para os serviços de propósito: ligar no meio estraga a atualização.
    fn updating(&mut self) -> bool;
    /// O arquivo do programa de um serviço. O PDV, que não é um, se acha pela pasta.
    fn program(&mut self, part: &Part) -> Option<PathBuf>;
    /// A versão que o Windows mostra nas propriedades do arquivo.
    fn file_version(&self, file: &Path) -> Option<String>;
    /// A página que o Pay mostra na porta dele.
    fn pay_page(&self, port: u16) -> Option<String> {
        pay::page(port)
    }
    /// Os PostgreSQL rodando aqui. Costuma ser um, mas há posto com dois.
    fn databases(&mut self) -> Vec<Postgres>;
    /// Relê os arquivos de configuração. Ninguém é desconectado.
    fn reload_database(&mut self, database: &Postgres) -> Result<(), String>;
    /// Põe `new` no lugar de `file` de uma vez, com as permissões que `file` tinha.
    fn replace_file(&mut self, new: &Path, file: &Path) -> std::io::Result<()> {
        std::fs::set_permissions(new, std::fs::metadata(file)?.permissions())?;
        std::fs::rename(new, file)
    }
    /// Quem atende nesta porta.
    fn listener(&mut self, port: u16) -> Option<Listener>;
    fn end_process(&mut self, pid: u32) -> Result<(), String>;
    fn firewall(&mut self) -> Firewall;
    /// Só para a rede de dentro. Tira também o bloqueio que o Windows cria para o programa do Pay
    /// quando alguém cancela a pergunta dele.
    fn open_port(&mut self, port: u16) -> Result<(), String>;
    fn antivirus(&mut self) -> Antivirus;
    /// Diminui uma proteção: só quando a pessoa pede e confirma.
    fn trust_services(&mut self) -> Result<(), String>;
    fn breath(&self) -> Duration {
        pay::BREATH
    }
    /// Os PDVs abertos, e quanto do Windows cada um usa.
    fn pdv_loads(&mut self) -> Vec<Load> {
        vec![]
    }
    /// As janelas abertas do PDV, e a última tecla de quem está no Windows.
    fn desk(&mut self) -> Desk {
        Desk::default()
    }
}

impl Station for Box<dyn Station> {
    fn root(&self) -> Option<PathBuf> {
        (**self).root()
    }
    fn service(&mut self, part: &Part) -> Service {
        (**self).service(part)
    }
    fn start(&mut self, part: &Part) -> Result<(), String> {
        (**self).start(part)
    }
    fn kill(&mut self, part: &Part) -> Result<(), String> {
        (**self).kill(part)
    }
    fn updating(&mut self) -> bool {
        (**self).updating()
    }
    fn program(&mut self, part: &Part) -> Option<PathBuf> {
        (**self).program(part)
    }
    fn file_version(&self, file: &Path) -> Option<String> {
        (**self).file_version(file)
    }
    fn pay_page(&self, port: u16) -> Option<String> {
        (**self).pay_page(port)
    }
    fn databases(&mut self) -> Vec<Postgres> {
        (**self).databases()
    }
    fn reload_database(&mut self, database: &Postgres) -> Result<(), String> {
        (**self).reload_database(database)
    }
    fn replace_file(&mut self, new: &Path, file: &Path) -> std::io::Result<()> {
        (**self).replace_file(new, file)
    }
    fn listener(&mut self, port: u16) -> Option<Listener> {
        (**self).listener(port)
    }
    fn end_process(&mut self, pid: u32) -> Result<(), String> {
        (**self).end_process(pid)
    }
    fn firewall(&mut self) -> Firewall {
        (**self).firewall()
    }
    fn open_port(&mut self, port: u16) -> Result<(), String> {
        (**self).open_port(port)
    }
    fn antivirus(&mut self) -> Antivirus {
        (**self).antivirus()
    }
    fn trust_services(&mut self) -> Result<(), String> {
        (**self).trust_services()
    }
    fn breath(&self) -> Duration {
        (**self).breath()
    }
    fn pdv_loads(&mut self) -> Vec<Load> {
        (**self).pdv_loads()
    }
    fn desk(&mut self) -> Desk {
        (**self).desk()
    }
}

/// O que procurar. Vem da API: erro novo não pede programa novo no posto.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Catalog {
    pub version: u32,
    pub rules: Vec<Rule>,
    pub ignore: Vec<String>,
    pub suspect: Vec<String>,
    /// As linhas que só saem quando o concentrador respondeu.
    #[serde(default)]
    pub answers: Vec<Rule>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub id: String,
    #[serde(default)]
    pub parts: Vec<String>,
    /// Todos na mesma linha, em minúsculas e sem acento.
    pub all: Vec<String>,
    #[serde(default)]
    pub none: Vec<String>,
    /// Na hora deste erro, guarda também os números do PDV.
    #[serde(default)]
    pub shot: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub part: &'static str,
    /// `unknown`: parece erro, e ninguém ensinou ainda.
    pub rule: String,
    /// De que tabela, ou o texto do desconhecido.
    pub subject: String,
    /// A última linha do desconhecido, como saiu: sem o número, o código de um erro não diz nada.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample: Option<String>,
    /// O número do PDV da nota. `Some(None)`: não deu para saber. `None`: não é o caso.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdv: Option<Option<String>>,
    #[serde(skip)]
    emitter: Emitter,
    pub count: u32,
    /// No relógio do posto, como o registro escreve.
    pub first_at: String,
    pub last_at: String,
}

/// A última resposta do concentrador, lida no registro. Ninguém aqui fala com ele: há equipamento
/// que só aceita uma conversa, e ela é do webPosto.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Answer {
    /// Que linha do catálogo reconheceu: ela diz o protocolo.
    pub by: String,
    /// Em segundos, e não em hora: o relógio do posto pode estar errado.
    pub ago: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartReport {
    pub key: &'static str,
    pub state: State,
    pub version: Option<String>,
    pub last_line_at: Option<String>,
    /// Rodando, mas calado além do normal.
    pub silent: bool,
    /// Tentou ligar várias vezes e desistiu por ora.
    pub gave_up: bool,
    /// Está com problema e o vigia ainda está tentando: não é hora de chamar ninguém.
    pub handling: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered: Option<Answer>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub part: &'static str,
    /// `started` ou `unstuck`.
    pub what: &'static str,
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub catalog_version: u32,
    pub parts: Vec<PartReport>,
    pub findings: Vec<Finding>,
    pub actions: Vec<Action>,
    /// O webPosto está sendo atualizado: serviço parado é o esperado.
    pub updating: bool,
    /// As linhas novas, só enquanto alguém acompanha.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// Onde as maquininhas encontram o Pay deste computador.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pay_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdv: Option<PdvConfig>,
    /// O que o medidor leu nos tanques, quando há um.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gauge: Option<Gauge>,
    /// Há quantos segundos não se vê ninguém usando, ou desde quando se olha.
    pub quiet: u64,
    /// O que foi a última coisa vista.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiet_after: Option<Sign>,
    /// Quanto do Windows o PDV usa, e as fotos dos erros dele. Poucas vezes por hora.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdv_load: Option<Told>,
}

/// O que a API manda de volta.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Orders {
    pub catalog: Option<Catalog>,
    #[serde(default)]
    pub guard: bool,
    pub follow: Option<String>,
    /// Este servidor entende o medidor de tanque.
    #[serde(default)]
    pub gauge: bool,
    /// E a baixa automática.
    #[serde(default)]
    pub autosale: bool,
}

#[derive(Default)]
struct Watched {
    tail: Tails,
    version: Option<String>,
    last_line_at: Option<String>,
    heard_at: Option<Instant>,
    bad_since: Option<(State, Instant)>,
    /// Quando se perguntou a versão ao Pay pela última vez.
    asked_at: Option<Instant>,
    attempts: Vec<Instant>,
    answered: Option<(String, Instant)>,
    /// O último comando de banco que o programa anotou, à espera da linha seguinte.
    command: Option<Command>,
}

pub struct Watcher<S> {
    station: S,
    catalog: Catalog,
    guard: bool,
    follow: Option<String>,
    /// Acabou de abrir: manda também o que já estava escrito.
    opened: bool,
    watched: HashMap<&'static str, Watched>,
    emitters: Emitters,
    doors: Doors,
    /// A versão de cada programa, e a data do arquivo quando foi lida.
    versions: HashMap<PathBuf, (Option<SystemTime>, Option<String>)>,
    /// O servidor entende o medidor de tanque.
    gauge: bool,
    gauged: Gauged,
    activity: Activity,
    /// O servidor entende a baixa automática.
    autosale: bool,
    /// O registro dela, a data dele e a última linha: só se abre de novo quando muda.
    last_written: Option<(PathBuf, SystemTime, Option<String>)>,
    /// O que ainda não chegou à API.
    findings: Vec<Finding>,
    actions: Vec<Action>,
    loads: Loads,
}

impl<S: Station> Watcher<S> {
    pub fn new(station: S) -> Self {
        Self {
            station,
            catalog: Catalog::default(),
            guard: false,
            follow: None,
            opened: false,
            watched: HashMap::new(),
            emitters: Emitters::default(),
            doors: Doors::default(),
            versions: HashMap::new(),
            gauge: false,
            gauged: Gauged::default(),
            activity: Activity::default(),
            autosale: false,
            last_written: None,
            findings: vec![],
            actions: vec![],
            loads: Loads::default(),
        }
    }

    /// Uma volta. `None` em computador que não é de posto.
    pub fn look(&mut self, now: Instant) -> Option<Report> {
        let root = self.station.root()?;
        self.activity.begin(now);
        let updating = self.station.updating();
        let pdv = pdv_program(&root);
        let mut parts = vec![];
        let mut lines = vec![];
        let mut shots = vec![];
        for part in &PARTS {
            if (part.key == GAUGE && !self.gauge) || (part.key == AUTOSALE && !self.autosale) {
                continue;
            }
            let service = self.station.service(part);
            // Há posto em que o programa veio na pasta e ninguém o instalou no Windows.
            let loose = (part.key == AUTOSALE)
                .then(|| loose_program(&root, part))
                .flatten();
            if service.state == State::Missing && loose.is_none() {
                self.watched.remove(part.key);
                continue;
            }
            let file = match part.key {
                "database" => None,
                "pdv" => pdv.clone(),
                _ => self.station.program(part).or(loose),
            };
            let wrote = match &file {
                Some(file) if part.key == AUTOSALE => self.last_written(&root, file),
                _ => None,
            };
            let from_file = file.and_then(|file| self.version_of(&file));
            let watched = self.watched.entry(part.key).or_default();
            if self.opened && self.follow.as_deref() == Some(part.key) {
                lines.extend(watched.tail.recent().iter().map(|line| cover(line)));
            }
            let before = watched.tail.spoke;
            let new = watched.tail.read(&root, &part.log);
            if before.is_some() && before != watched.tail.spoke {
                // Passou a gravar de outro jeito: é outra versão, e ela pode não se dizer.
                watched.version = None;
            }
            for line in new {
                watched.heard_at = Some(now);
                if let Some(at) = stamp(&line) {
                    watched.last_line_at = Some(at.to_owned());
                }
                let folded = fold(&line);
                self.activity.heard(part.key, &folded, stamp(&line), now);
                if let Some(version) = told_version(part.key, &folded) {
                    watched.version = Some(version);
                }
                if let Some(by) = answer(&self.catalog, part.key, &folded) {
                    watched.answered = Some((by.to_owned(), now));
                }
                if part.key == GAUGE {
                    self.gauged.read(&line, stamp(&line), now);
                }
                if part.key == "pdv" {
                    self.loads.heard(&line);
                    shots.extend(shot(&self.catalog, &folded));
                }
                let at = watched.last_line_at.clone().unwrap_or_default();
                let emitter = self.emitters.hear(part.key, &folded, now);
                note(
                    &mut self.findings,
                    &self.catalog,
                    part.key,
                    &line,
                    &folded,
                    &at,
                    emitter,
                    &mut watched.command,
                );
                if self.follow.as_deref() == Some(part.key) {
                    lines.push(cover(&line));
                }
            }
            if service.state != State::Running {
                watched.heard_at = None;
            }
            let heard = *watched.heard_at.get_or_insert(now);
            if service.state != State::Running {
                watched.asked_at = None;
            } else if part.key == "pay" {
                // Sem resposta, ele pode ainda estar subindo.
                let wait = if watched.version.is_some() {
                    ASK_AGAIN
                } else {
                    ASK_SOON
                };
                if watched
                    .asked_at
                    .map_or(true, |at| now.duration_since(at) >= wait)
                {
                    watched.asked_at = Some(now);
                    let port = pay_port(&root).unwrap_or(PAY_PORT);
                    let told = self.station.pay_page(port);
                    watched.version = told
                        .as_deref()
                        .and_then(version_in)
                        .or(watched.version.take());
                }
            }
            let silent = service.state == State::Running
                && part
                    .silence
                    .is_some_and(|max| now.duration_since(heard) > max);
            // Quem nunca escreveu desde que o vigia olha pode só ter o registro em outro lugar.
            let frozen = silent && watched.last_line_at.is_some();
            let bad = service.state != State::Running || frozen;
            let guarded = self.guard && part.guarded && service.automatic;
            let mut fixed = false;
            if guarded && !updating {
                if let Some(action) =
                    guard(&mut self.station, part, service.state, frozen, watched, now)
                {
                    fixed = action.ok;
                    self.actions.push(action);
                }
            } else {
                watched.bad_since = None;
            }
            // O registro diz a de quem está rodando; o arquivo, a de quem rodaria.
            let version = watched.version.clone().or(from_file);
            let gave_up = bad && !fixed && watched.attempts.len() >= ATTEMPTS;
            parts.push(PartReport {
                key: part.key,
                state: service.state,
                version,
                last_line_at: watched.last_line_at.clone().or(wrote),
                silent,
                gave_up,
                handling: guarded && bad && !gave_up,
                answered: watched.answered.as_ref().map(|(by, at)| Answer {
                    by: by.clone(),
                    ago: now.duration_since(*at).as_secs(),
                }),
            });
        }
        if !shots.is_empty() || self.loads.is_due(now) {
            self.look_at_pdv(now);
        }
        for rule in &shots {
            let version = self.pdv_version();
            self.loads.failed(rule, version.as_deref(), now);
        }
        self.opened = false;
        self.look_at_desk(now);
        let (quiet, quiet_after) = self.activity.quiet(now, false);
        drop_code(&mut lines);
        // As mais novas: quem abre quer o que está acontecendo.
        lines.drain(..lines.len().saturating_sub(MAX_LIVE));
        let pay = parts.iter().any(|p| p.key == "pay");
        let gauge = parts.iter().any(|p| p.key == GAUGE);
        Some(Report {
            catalog_version: self.catalog.version,
            parts,
            findings: self
                .findings
                .iter()
                .filter(|found| self.gauge || found.part != GAUGE)
                .map(|found| Finding {
                    pdv: self.emitters.number(&found.emitter),
                    ..found.clone()
                })
                .collect(),
            actions: self
                .actions
                .iter()
                .filter(|action| self.gauge || action.part != GAUGE)
                .cloned()
                .collect(),
            updating,
            lines,
            pay_port: pay.then(|| pay_port(&root)).flatten(),
            pdv: pdv_config::read(&join(&root, PDV_CONFIG)).map(|config| PdvConfig {
                version: self
                    .watched
                    .get("pdv")
                    .and_then(|watched| watched.version.clone())
                    .or_else(|| self.version_of(&pdv?)),
                ..config
            }),
            gauge: gauge.then(|| self.gauged.told(now)),
            quiet: quiet.as_secs(),
            quiet_after,
            pdv_load: self.loads.told(now),
        })
    }

    /// Olha os PDVs abertos agora. Chame também antes de fechar um: depois, não há o que ler.
    pub fn look_at_pdv(&mut self, now: Instant) {
        let Some(root) = self.station.root() else {
            return;
        };
        let mut open = self.station.pdv_loads();
        open.retain(|load| is_pdv(&load.path, &root));
        let version = self.pdv_version();
        self.loads.look(open, version.as_deref(), now);
    }

    fn pdv_version(&mut self) -> Option<String> {
        let told = self.watched.get("pdv").and_then(|w| w.version.clone());
        told.or_else(|| {
            let root = self.station.root()?;
            self.version_of(&pdv_program(&root)?)
        })
    }

    pub fn is_updating(&mut self) -> bool {
        self.station.updating()
    }

    fn look_at_desk(&mut self, now: Instant) {
        let Some(root) = self.station.root() else {
            return;
        };
        let desk = self.station.desk();
        self.activity.looked(&desk, |path| is_pdv(path, &root), now);
    }

    /// Há quanto tempo ninguém usa este computador, olhando a tela de novo agora, e o que foi a última coisa
    /// vista. `agreed`: a pessoa de lá acabou de concordar com o reinício.
    pub fn quiet_for(&mut self, now: Instant, agreed: bool) -> (Duration, Option<Sign>) {
        self.look_at_desk(now);
        self.activity.quiet(now, agreed)
    }

    /// A pasta do webPosto.
    pub fn root(&self) -> Option<PathBuf> {
        self.station.root()
    }

    /// O servidor não respondeu: pode ter voltado a um de antes, que não entende o medidor.
    pub fn unheard(&mut self) {
        self.gauge = false;
        self.autosale = false;
    }

    /// Abre o arquivo só quando ele muda: atualizou, a data é outra.
    fn version_of(&mut self, file: &Path) -> Option<String> {
        let changed = std::fs::metadata(file).ok()?.modified().ok();
        if let Some((at, version)) = self.versions.get(file) {
            if *at == changed {
                return version.clone();
            }
        }
        let version = self
            .station
            .file_version(file)
            .and_then(|version| quality_version(&version));
        self.versions
            .insert(file.to_owned(), (changed, version.clone()));
        version
    }

    /// A última linha com data do registro de um programa. A pasta com o nome dele é o costume da
    /// Quality (Leitura, Fiscal, PDV e Pulser). Sem ela, ou sem data na linha, não se sabe.
    fn last_written(&mut self, root: &Path, program: &Path) -> Option<String> {
        let name = program.file_stem()?.to_str()?;
        let folder = root.join("LOG").join(name);
        let path = log_files::latest(
            [
                Some(folder.join(format!("{name}.log"))),
                log_files::newest(&folder),
            ]
            .into_iter()
            .flatten(),
        )?;
        let changed = log_files::modified(&path)?;
        if let Some((before, at, line)) = &self.last_written {
            if *before == path && *at == changed {
                return line.clone();
            }
        }
        let tail = Tail {
            offset: std::fs::metadata(&path).ok()?.len(),
            path: Some(path.clone()),
            ..Tail::default()
        };
        let lines = tail.recent();
        let line = lines.iter().rev().find_map(|line| stamp(line));
        let line = line.map(str::to_owned);
        self.last_written = Some((path, changed, line.clone()));
        line
    }

    /// Alguém acompanha as linhas agora.
    pub fn is_followed(&self) -> bool {
        self.follow.is_some()
    }

    /// A API recebeu a volta anterior e respondeu.
    pub fn delivered(&mut self, orders: Orders) {
        // O do medidor pode não ter ido: espera o servidor dizer que o entende.
        let kept = !self.gauge;
        self.findings.retain(|found| kept && found.part == GAUGE);
        self.actions.retain(|action| kept && action.part == GAUGE);
        self.loads.delivered();
        if let Some(catalog) = orders.catalog {
            self.catalog = catalog;
        }
        self.guard = orders.guard;
        self.gauge = orders.gauge;
        self.autosale = orders.autosale;
        self.opened = orders.follow.is_some() && orders.follow != self.follow;
        self.follow = orders.follow;
    }

    /// `pause` para o webPosto enquanto o script roda, para ninguém gravar no meio.
    pub fn run_sql(&mut self, script: &Script, pause: bool) -> Result<String, String> {
        let found = self.station.databases();
        let Some(Postgres { psql, port, .. }) = database::home(&found, script) else {
            return Err("Não achei o PostgreSQL neste computador.".to_owned());
        };
        if !pause {
            let done = database::run(psql, *port, script);
            if done.is_ok() {
                self.doors.is_home(*port);
            }
            return done;
        }
        // Senha errada não pode parar o posto.
        database::knock(psql, *port, script)?;
        self.paused(script.rows, |_| database::run(psql, *port, script))
    }

    /// Onde guardar o bilhete de quem abriu o banco sem senha.
    pub fn keeping_ticket(mut self, place: PathBuf) -> Self {
        self.doors = Doors::new(place);
        self
    }

    /// Uma pessoa pediu como `postgres` e não sabe a senha.
    pub fn run_sql_without_password(
        &mut self,
        script: &Script,
        pause: bool,
        command_id: &str,
        clock: &dyn Fn() -> i64,
    ) -> Result<String, String> {
        let found = self.station.databases();
        if found.is_empty() {
            return Err("Não achei o PostgreSQL neste computador.".to_owned());
        }
        let mut doors = std::mem::take(&mut self.doors);
        let done = if pause {
            let ask = Script {
                sql: "SELECT 1;",
                rows: false,
                ..*script
            };
            // Entra uma vez antes: se não der, o posto não para.
            doors
                .pick(&mut self.station, &found, script, command_id, clock)
                .and_then(|home| {
                    doors.enter(&mut self.station, &home, &ask, command_id, clock)?;
                    self.paused(script.rows, |station| {
                        doors.enter(station, &home, script, command_id, clock)
                    })
                })
        } else {
            doors.run(&mut self.station, &found, script, command_id, clock)
        };
        self.doors = doors;
        done
    }

    /// Fecha o que tiver ficado aberto. Chame sempre, mesmo sem rede.
    pub fn watch_doors(&mut self, now: Instant, clock: &dyn Fn() -> i64) {
        self.doors.watch(&mut self.station, now, clock);
    }

    pub fn doors(&self) -> &[Opening] {
        self.doors.told()
    }

    pub fn doors_heard(&mut self, count: usize) {
        self.doors.heard(count);
    }

    /// Para os serviços que estiverem ligados, faz, e liga de volta os mesmos, dê certo ou não.
    fn paused(
        &mut self,
        rows: bool,
        work: impl FnOnce(&mut S) -> Result<String, String>,
    ) -> Result<String, String> {
        if self.station.updating() {
            return Err("O webPosto está sendo atualizado. Tente quando terminar.".to_owned());
        }
        let mut stopped = vec![];
        let mut refused = None;
        for part in PARTS.iter().filter(|p| p.guarded) {
            if matches!(
                self.station.service(part).state,
                State::Missing | State::Stopped
            ) {
                continue;
            }
            stopped.push(part);
            if let Err(error) = self.station.kill(part) {
                refused = Some(format!("Um serviço não parou, e nada foi mudado. {error}"));
                break;
            }
        }
        let done = match refused {
            Some(error) => Err(error),
            None => work(&mut self.station),
        };
        let mut silent = vec![];
        for part in stopped {
            if let Some(watched) = self.watched.get_mut(part.key) {
                watched.attempts.clear();
                watched.bad_since = None;
                watched.heard_at = None;
            }
            if self.station.start(part).is_err() {
                silent.push(part.programs[0]);
            }
        }
        if silent.is_empty() {
            return done;
        }
        let warning = format!(
            "Não ligou de volta: {}. O vigia tenta de novo.",
            silent.join(", ")
        );
        match done {
            // Em colunas, a frase estragaria a tabela: o alerta do vigia avisa.
            Ok(output) if rows => Ok(output),
            Ok(output) => Ok([output, warning].join("\n")),
            Err(error) => Err([error, warning].join(" ")),
        }
    }

    pub fn shortcuts(&mut self) -> Shortcuts {
        let mut groups: Vec<_> = self
            .station
            .databases()
            .iter()
            .map(|d| Group {
                title: d.title(),
                paths: d.configs().iter().map(|p| shown(p)).collect(),
            })
            .collect();
        let mut folders = vec![];
        if let Some(root) = self.station.root() {
            groups.push(Group {
                title: "webPosto".to_owned(),
                paths: configs_in(&root.join("Conf")),
            });
            folders.extend(root.ancestors().map(shown));
        }
        groups.retain(|g| !g.paths.is_empty());
        Shortcuts { groups, folders }
    }

    /// O PostgreSQL que lê este arquivo.
    pub fn database_of(&mut self, path: &str) -> Option<Postgres> {
        let file = std::fs::canonicalize(path).ok()?;
        self.station.databases().into_iter().find(|d| {
            d.configs()
                .iter()
                .any(|c| std::fs::canonicalize(c).map_or(false, |c| c == file))
        })
    }

    /// Onde a Leitura Automação escreve, se este computador tem webPosto.
    /// Onde procurar cópia do banco. `None`: sem webPosto.
    pub fn where_to_look(&mut self) -> Option<copies::Ask> {
        Some(copies::Ask {
            station: Some(self.station.root()?),
            data: self
                .station
                .databases()
                .into_iter()
                .filter_map(|database| database.data)
                .collect(),
        })
    }

    pub fn automation_folder(&self) -> Option<PathBuf> {
        Some(join(&self.station.root()?, automation_log::FOLDER))
    }

    pub fn reload_database(&mut self, path: &str) -> Result<(), String> {
        let database = self
            .database_of(path)
            .ok_or("Este arquivo não é de um banco que esteja rodando.")?;
        self.station.reload_database(&database)
    }

    /// Um passo de "o Pay não conecta". Devolve a frase, certo ou não.
    pub fn check_pay(&mut self, step: &str, fix: bool) -> Result<String, String> {
        let root = self
            .station
            .root()
            .ok_or("Este computador não tem webPosto.")?;
        let port = pay_port(&root).unwrap_or(PAY_PORT);
        if fix {
            // O vigia não pode ligar por conta própria enquanto se conserta.
            if let Some(watched) = self.watched.get_mut("pay") {
                watched.attempts.clear();
                watched.bad_since = None;
            }
        }
        pay::check(&mut self.station, port, step, fix)
    }

    /// O IP do servidor mudou: acerta para onde este PDV auxiliar aponta.
    pub fn point_to_server(&mut self, server: &str) -> Result<String, String> {
        let root = self
            .station
            .root()
            .ok_or("Este computador não tem webPosto.")?;
        pdv_config::point_to(&join(&root, PDV_CONFIG), server)
    }

    /// Alguém pediu, e por isso não espera nem conta tentativa.
    pub fn restart(&mut self, key: &str) -> Result<(), String> {
        let part = part(key)
            .filter(|p| p.guarded)
            .ok_or("Esta parte não se reinicia daqui.")?;
        match self.station.service(part).state {
            State::Missing => return Err("Este computador não tem este serviço.".to_owned()),
            State::Stopped => {}
            _ => self.station.kill(part)?,
        }
        if let Some(watched) = self.watched.get_mut(part.key) {
            watched.attempts.clear();
            watched.bad_since = None;
        }
        self.station.start(part)
    }
}

fn guard(
    station: &mut impl Station,
    part: &'static Part,
    state: State,
    frozen: bool,
    watched: &mut Watched,
    now: Instant,
) -> Option<Action> {
    if state == State::Running && !frozen {
        watched.bad_since = None;
        return None;
    }
    let since = match watched.bad_since {
        Some((before, at)) if before == state => at,
        // O silêncio já foi a espera.
        _ if frozen => now,
        _ => {
            watched.bad_since = Some((state, now));
            return None;
        }
    };
    let stuck = state != State::Stopped;
    if !frozen && now.duration_since(since) < if stuck { STUCK } else { GRACE } {
        return None;
    }
    watched
        .attempts
        .retain(|at| now.duration_since(*at) < WINDOW);
    if watched.attempts.len() >= ATTEMPTS {
        return None;
    }
    watched.attempts.push(now);
    watched.bad_since = None;
    // Religado, tem o tempo dele para voltar a escrever.
    watched.heard_at = None;
    let done = if stuck {
        station.kill(part).and_then(|()| station.start(part))
    } else {
        station.start(part)
    };
    Some(Action {
        part: part.key,
        what: if stuck { "unstuck" } else { "started" },
        ok: done.is_ok(),
        message: done.err().unwrap_or_default(),
    })
}

fn matches(rule: &Rule, part: &str, folded: &str) -> bool {
    (rule.parts.is_empty() || rule.parts.iter().any(|p| p == part))
        && !rule.all.is_empty()
        && rule.all.iter().all(|w| folded.contains(w.as_str()))
        && !rule.none.iter().any(|w| folded.contains(w.as_str()))
}

/// O erro desta linha pede a foto dos números do PDV.
fn shot(catalog: &Catalog, folded: &str) -> Option<String> {
    let rule = catalog.rules.iter().find(|r| matches(r, "pdv", folded))?;
    rule.shot.then(|| rule.id.clone())
}

fn answer<'a>(catalog: &'a Catalog, part: &str, folded: &str) -> Option<&'a str> {
    let found = catalog.answers.iter().find(|r| matches(r, part, folded))?;
    Some(&found.id)
}

#[allow(clippy::too_many_arguments)]
fn note(
    findings: &mut Vec<Finding>,
    catalog: &Catalog,
    part: &'static str,
    line: &str,
    folded: &str,
    at: &str,
    emitter: Emitter,
    command: &mut Option<Command>,
) {
    let has = |words: &[String]| words.iter().any(|w| folded.contains(w.as_str()));
    let rule = catalog.rules.iter().find(|r| matches(r, part, folded));
    // A regra vem antes do ruído: o banco avisa de coisa grave em linha que parece rotina.
    let already = ["already exist"].iter().any(|w| folded.contains(w));
    let routine = is_routine(part, folded);
    let stamped = stamp(line).is_some();
    // O comando que o programa anotou não é erro. A linha seguinte diz se ele falhou.
    let after = if stamped {
        command.take()
    } else {
        command.clone()
    };
    if stamped && rule.is_none() {
        if let Some(found) = command::whole(told(line)) {
            *command = Some(found);
            return;
        }
    }
    // Sem data, só vale o que é com certeza a resposta do banco: o comando pode ter várias linhas.
    let answer = !stamped && after.is_some() && command::is_answer(folded);
    if answer {
        *command = None;
    }
    let (rule, subject, sample) = match rule {
        Some(rule) if !already && routine => (rule.id.clone(), String::new(), None),
        Some(rule) if !already => (rule.id.clone(), quoted(line), None),
        _ if already
            || routine
            || has(&catalog.ignore)
            || (!stamped && !answer)
            || (stamped && !has(&catalog.suspect)) =>
        {
            return
        }
        _ => {
            let (shape, sample) = if answer {
                // Os dois cortam a data, que esta linha não tem.
                let dated = format!("{:19} {line}", "");
                (shape(&dated), sample(&dated))
            } else {
                (shape(line), sample(line))
            };
            // Com data, a linha seguinte a uma consulta pode ser de outro assunto.
            let of = after.filter(|c| answer || c.writes);
            let with = |text: String| match &of {
                Some(c) => format!("{}. Causa: {text}", c.named()),
                None => text,
            };
            ("unknown".to_owned(), with(shape), Some(with(sample)))
        }
    };
    // O desconhecido se junta pelo texto, seja de quem for.
    let emitter = if sample.is_some() {
        Emitter::Unsaid
    } else {
        emitter
    };
    if let Some(found) = findings
        .iter_mut()
        .find(|f| f.part == part && f.rule == rule && f.subject == subject && f.emitter == emitter)
    {
        found.sample = sample;
        // O mesmo erro sai em duas ou três linhas no mesmo segundo.
        if found.last_at != at {
            found.count += 1;
            found.last_at = at.to_owned();
        }
    } else if findings.len() < MAX_FINDINGS {
        findings.push(Finding {
            part,
            rule,
            subject,
            sample,
            pdv: None,
            emitter,
            count: 1,
            first_at: at.to_owned(),
            last_at: at.to_owned(),
        });
    }
}

/// O Pay escreve nestas linhas tudo o que entra e sai, com dado de gente. Delas só sai o nome da regra.
fn is_routine(part: &str, folded: &str) -> bool {
    part == "pay" && matches!(folded.split_whitespace().nth(1), Some("debug" | "trace"))
}

/// `2026-12-30 18:00:30`, no começo da linha.
fn stamp(line: &str) -> Option<&str> {
    let text = line.get(..19)?;
    let ok = text.bytes().enumerate().all(|(i, b)| match i {
        4 | 7 => b == b'-',
        10 => b == b' ' || b == b'T',
        13 | 16 => b == b':',
        _ => b.is_ascii_digit(),
    });
    ok.then_some(text)
}

/// Minúsculas, sem acento: o mesmo programa escreve dos dois jeitos.
/// Onde cada programa escreve a própria versão. O PDV só a diz na nota que emite.
fn told_version(part: &str, folded: &str) -> Option<String> {
    let before = match part {
        "pumps" => "versao servico:",
        "fiscal" => "servicoverificaatualizacao - versao atual:",
        "cloud" => "verificaratualizacao - versao:",
        GAUGE => "versao atual:",
        "pdv" => "<verproc>",
        _ => return None,
    };
    let at = folded.find(before)? + before.len();
    quality_version(&folded[at..])
}

/// A primeira versão que aparecer no texto, seja página ou JSON.
fn version_in(text: &str) -> Option<String> {
    let (_, body) = text.split_once("\r\n\r\n").unwrap_or(("", text));
    body.split(|c: char| !c.is_ascii_digit() && c != '.')
        .map(|word| word.trim_matches('.'))
        .find_map(quality_version)
}

/// "26.06.7.5": ano, mês e o resto. Outro formato é o que o programa traz sem ninguém ter
/// preenchido ("1.0.0.0"), ou a versão de uma peça dele, e enganaria.
fn quality_version(text: &str) -> Option<String> {
    let text = text.trim_start();
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let version = text[..end].trim_end_matches('.');
    let pieces = version
        .split('.')
        .map(|piece| piece.parse::<u32>().ok())
        .collect::<Option<Vec<_>>>()?;
    let fits = matches!(pieces[..], [year, month, _] | [year, month, _, _]
        if (20..100).contains(&year) && (1..=12).contains(&month));
    (fits && version.len() <= 20).then(|| version.to_owned())
}

fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// O nome de tabela ou coluna que o banco põe entre aspas. Nada mais: pode ser dado de cliente.
fn quoted(line: &str) -> String {
    let name = line.split('"').nth(1).unwrap_or("");
    let safe = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    if name.len() <= 80 && name.contains('_') && name.chars().all(safe) {
        name.to_owned()
    } else {
        String::new()
    }
}

/// O que a linha diz, sem a hora e sem o corpo da mensagem, que pode ter dado de cliente.
fn told(line: &str) -> &str {
    let text = line
        .get(19..)
        .unwrap_or("")
        .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ':' | '-' | ' '));
    let body = ["{", "[\"", "<?xml", "<NFe"]
        .iter()
        .filter_map(|start| text.find(start))
        .min();
    // A chave fica, para se ver que havia mais.
    body.map_or(text, |at| &text[..=at])
}

/// O desconhecido, sem o que muda de uma vez para outra: números e o que está entre aspas simples.
fn shape(line: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in told(line).chars() {
        if c == '\'' {
            inside = !inside;
            out.push('\'');
        } else if inside {
        } else if c.is_ascii_digit() {
            if !out.ends_with('#') {
                out.push('#');
            }
        } else {
            out.push(c);
        }
        if out.len() > 160 {
            break;
        }
    }
    command::without(secrets(&out).trim())
}

/// A mesma linha como saiu. Cobre antes de cortar: um segredo pela metade não se reconhece.
fn sample(line: &str) -> String {
    // O comando sai antes: cortado pelo meio, não se reconhece.
    let covered = personal(&secrets(&command::without(told(line))));
    covered
        .chars()
        .take(300)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Os instaladores da Quality. Enquanto um roda, serviço parado é o esperado, e ninguém o religa.
pub fn is_installer(program: &str) -> bool {
    let name: String = program
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase();
    ["atualizar", "setuppdv", "qualitysetup"]
        .iter()
        .any(|start| name.starts_with(start))
}

/// Para acompanhar ao vivo. Número comum passa: código de erro, endereço, nota, IP e valor são o que
/// explica o problema. Ficam cobertos segredo, certificado, CPF e cartão.
fn cover(line: &str) -> String {
    let (when, rest) = match stamp(line) {
        Some(when) => (when, &line[19..]),
        None => ("", line),
    };
    let rest = match rest.find("<?xml").or_else(|| rest.find("<NFe")) {
        Some(at) => format!("{}[nota]", &rest[..at]),
        None => rest.to_owned(),
    };
    let covered = personal(&secrets(&rest));
    format!("{when}{}", covered.chars().take(600).collect::<String>())
}

/// CPF e cartão, pelo nome que vem antes ou pelo próprio formato.
fn personal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let (before, from) = rest.split_at(start);
        out.push_str(before);
        let end = number_end(from);
        let (number, after) = from.split_at(end);
        // Grudado em letra é código, como C0000006.
        let glued = out.ends_with(|c: char| c.is_alphanumeric())
            || after.starts_with(|c: char| c.is_alphanumeric());
        let hide = !glued && is_personal(&out, number);
        out.push_str(if hide { "######" } else { number });
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Até onde vai o número, com o ponto, o traço ou o espaço de quem escreve CPF e cartão.
fn number_end(text: &str) -> usize {
    let bytes = text.as_bytes();
    let run = |from: usize| {
        bytes[from..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    // 000.000.000-00
    if bytes.len() >= 14
        && [run(0), run(4), run(8), run(12)] == [3, 3, 3, 2]
        && (bytes[3], bytes[7], bytes[11]) == (b'.', b'.', b'-')
    {
        return 14;
    }
    // 0000 0000 0000 0000
    if bytes.len() >= 19
        && [0, 5, 10, 15].iter().all(|at| run(*at) == 4)
        && matches!(bytes[4], b' ' | b'-')
        && bytes[9] == bytes[4]
        && bytes[14] == bytes[4]
    {
        return 19;
    }
    run(0)
}

fn is_personal(before: &str, number: &str) -> bool {
    let digits: Vec<u32> = number.chars().filter_map(|c| c.to_digit(10)).collect();
    if number.len() == 14 && number.contains('.') {
        return true;
    }
    // O nome do campo, colado no valor.
    let name =
        before.trim_end_matches(|c: char| matches!(c, '"' | '\'' | '=' | ':' | '>' | ' ' | '['));
    let last = name.char_indices().rev().nth(5).map_or(0, |(at, _)| at);
    let named = name[last..].to_lowercase();
    match digits.len() {
        1..=5 => false,
        // CNPJ, de empresa, tem 14.
        n if n <= 11 && named.ends_with("cpf") => true,
        n if n <= 19 && (named.ends_with("cartao") || named.ends_with("cartão")) => true,
        11 => is_cpf(&digits),
        15..=19 => matches!(digits[0], 2..=6) && luhn(&digits),
        _ => false,
    }
}

fn is_cpf(digits: &[u32]) -> bool {
    let check = |n: usize| {
        let sum: u32 = digits[..n]
            .iter()
            .zip((2..=n as u32 + 1).rev())
            .map(|(d, weight)| d * weight)
            .sum();
        sum * 10 % 11 % 10
    };
    digits.iter().any(|d| *d != digits[0]) && check(9) == digits[9] && check(10) == digits[10]
}

/// A conta que todo número de cartão fecha.
fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| match d * (1 + i as u32 % 2) {
            twice if twice > 9 => twice - 9,
            value => value,
        })
        .sum();
    sum % 10 == 0
}

const HIDDEN: &str = "[código escondido]";
fn is_code(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')
}

/// Certificado e assinatura viajam assim: o Integra escreve o certificado do posto no registro.
fn hide_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    // O espaço do fim só fecha a última sequência.
    for c in text.chars().chain(std::iter::once(' ')) {
        if is_code(c) {
            run.push(c);
            continue;
        }
        // Só algarismo é número comum, como a linha de um boleto.
        let code = run.len() >= 48 && !run.bytes().all(|b| b.is_ascii_digit());
        out.push_str(if code { HIDDEN } else { &run });
        run.clear();
        out.push(c);
    }
    out.pop();
    out
}

/// O resto do bloco, inclusive a última linha, que é curta.
fn drop_code(lines: &mut Vec<String>) {
    let mut inside = false;
    lines.retain(|line| {
        let rest = inside && !line.is_empty() && line.chars().all(is_code);
        let again = inside && line == HIDDEN;
        if !rest {
            inside = line.ends_with(HIDDEN);
        }
        !rest && !again
    });
}

fn secrets(text: &str) -> String {
    let mut out = hide_code(text);
    // No INSERT, o nome da coluna fica longe do valor: não dá para saber qual é, e vão todos.
    let folded = out.to_ascii_lowercase();
    if let Some(at) = folded
        .find("insert into")
        .and_then(|_| folded.find("values"))
    {
        let columns = &folded[..at];
        if ["senha", "password", "token", "secret", "_csc"]
            .iter()
            .any(|word| columns.contains(word))
        {
            out.truncate(at + "values".len());
            out.push_str(" ***");
        }
    }
    // `bearer` antes de `authorization`: senão o que se cobre é a palavra, e a chave fica à vista.
    for word in [
        "senha",
        "password",
        "passwd",
        "bearer",
        "basic",
        "token",
        "secret",
        "authorization",
        "api_key",
        "api-key",
        "apikey",
        "access_key",
        "private_key",
        "csc",
        // Como a chave se chama no cadastro do PDV, com ou sem cedilha.
        "a do contribuinte",
    ] {
        let mut from = 0;
        while let Some(found) = out
            .get(from..)
            .and_then(|t| t.to_ascii_lowercase().find(word))
        {
            let start = from + found + word.len();
            let value = out[start..]
                .find(|c: char| !matches!(c, '"' | '\'' | '=' | ':' | ' ' | '>' | ')' | ']'))
                .map(|i| start + i);
            // "CSC não configurado" é o erro, e não o valor.
            let loose = matches!(word, "csc" | "basic" | "a do contribuinte")
                && out[start..value.unwrap_or(start)].trim().is_empty()
                && !(word == "basic" && is_credential(&out[value.unwrap_or(start)..]));
            let Some(value) = value.filter(|v| *v > start && !loose) else {
                from = start;
                continue;
            };
            // Entre aspas, a senha pode ter espaço e vírgula: vai até a aspa que fecha.
            let quote = out[start..value]
                .chars()
                .last()
                .filter(|c| matches!(c, '"' | '\''));
            let end = out[value..]
                .find(|c: char| match quote {
                    Some(quote) => c == quote,
                    None => {
                        c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '&' | '}' | '<')
                    }
                })
                .map_or(out.len(), |i| value + i);
            out.replace_range(value..end, "***");
            from = value + 3;
        }
    }
    out
}

/// Usuário e senha em base64, como vão em `Authorization: Basic`.
fn is_credential(text: &str) -> bool {
    let run = text.chars().take_while(|c| is_code(*c)).count();
    run >= 8
        && text[..run].contains(|c: char| c.is_ascii_digit() || c.is_ascii_uppercase() || c == '=')
}

/// Os lugares em que um programa pode gravar, cada um lido de onde parou. Lugar que não cresce não diz
/// nada, e por isso a sobra de outra versão não se mistura com o registro vivo.
#[derive(Default)]
struct Tails {
    each: Vec<Tail>,
    /// O último que trouxe linha.
    spoke: Option<usize>,
}

impl Tails {
    fn read(&mut self, root: &Path, log: &Log) -> Vec<String> {
        let places = match log {
            Log::AnyOf(places) => places,
            one => std::slice::from_ref(one),
        };
        self.each.resize_with(places.len(), Tail::default);
        // Já se acompanhava um, e o outro não existia: tudo nele é novo.
        let following = self.each.iter().any(|tail| tail.path.is_some());
        let mut told: Vec<_> = self
            .each
            .iter_mut()
            .zip(places)
            .enumerate()
            .map(|(i, (tail, place))| (tail.read(root, place, following), tail.changed, i))
            .filter(|(lines, ..)| !lines.is_empty())
            .collect();
        told.sort_by_key(|(_, changed, i)| (*changed, *i));
        self.spoke = told.last().map(|(.., i)| *i).or(self.spoke);
        told.into_iter().flat_map(|(lines, ..)| lines).collect()
    }

    fn recent(&self) -> Vec<String> {
        let live = self.spoke.and_then(|i| self.each.get(i)).or_else(|| {
            let paths = self.each.iter().filter_map(|tail| tail.path.clone());
            let path = log_files::latest(paths);
            self.each.iter().find(|tail| tail.path == path)
        });
        live.map_or(vec![], Tail::recent)
    }
}

/// Lê só o que foi escrito desde a última vez.
#[derive(Default)]
struct Tail {
    path: Option<PathBuf>,
    /// A data do arquivo na última olhada.
    changed: Option<SystemTime>,
    offset: u64,
    /// Linha que ainda não terminou de ser escrita.
    rest: Vec<u8>,
    /// O arquivo anterior e até onde foi lido: o relógio pode voltar para ele.
    before: Option<(PathBuf, u64)>,
}

impl Tail {
    /// `appeared`: se é a primeira vez que se acha o arquivo, ele acabou de nascer.
    fn read(&mut self, root: &Path, log: &Log, appeared: bool) -> Vec<String> {
        let path = match log {
            Log::AnyOf(_) | Log::None => return vec![],
            Log::File(name) => Some(join(root, name)),
            Log::ByDay(name) => log_files::newest(&join(root, name)),
        };
        let Some(path) = path else { return vec![] };
        let Ok(found) = std::fs::metadata(&path) else {
            return vec![];
        };
        let changed = found.modified().ok();
        let mut lines = vec![];
        if self.path.as_ref() != Some(&path) {
            let from = match (&self.path, &self.before) {
                // O primeiro começa do fim: o passado já foi contado, ou é de antes do vigia.
                (None, _) if !appeared => found.len(),
                (Some(_), Some((before, offset))) if *before == path => *offset,
                // Apagaram o mais novo, e este é mais velho que ele.
                (Some(_), _) if changed < self.changed => found.len(),
                _ => 0,
            };
            // O que foi escrito no anterior entre a última olhada e a troca.
            lines = self.finish();
            self.path = Some(path);
            self.offset = from;
        }
        self.changed = changed;
        lines.extend(self.more());
        lines
    }

    fn finish(&mut self) -> Vec<String> {
        let mut lines = self.more();
        lines.extend(split(&std::mem::take(&mut self.rest)));
        self.before = self.path.take().map(|path| (path, self.offset));
        lines
    }

    fn more(&mut self) -> Vec<String> {
        let Some(mut file) = self.path.as_ref().and_then(|p| File::open(p).ok()) else {
            return vec![];
        };
        let size = file.metadata().map_or(0, |m| m.len());
        if size < self.offset {
            // Encheu e recomeçou.
            self.offset = 0;
            self.rest.clear();
        }
        if size.saturating_sub(self.offset) > MAX_READ {
            self.offset = size - MAX_READ;
            self.rest.clear();
        }
        let mut bytes = std::mem::take(&mut self.rest);
        let wanted = size.saturating_sub(self.offset);
        if wanted == 0 || file.seek(SeekFrom::Start(self.offset)).is_err() {
            self.rest = bytes;
            return vec![];
        }
        let read = file.take(wanted).read_to_end(&mut bytes).unwrap_or(0);
        self.offset += read as u64;
        let end = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        self.rest = bytes.split_off(end);
        if self.rest.len() > MAX_READ as usize {
            self.rest.clear();
        }
        split(&bytes)
    }

    /// As linhas de antes do ponto em que a leitura está.
    fn recent(&self) -> Vec<String> {
        let end = self.offset.saturating_sub(self.rest.len() as u64);
        let start = end.saturating_sub(RECENT);
        let Some(mut file) = self.path.as_ref().and_then(|p| File::open(p).ok()) else {
            return vec![];
        };
        let mut bytes = vec![];
        if file.seek(SeekFrom::Start(start)).is_err()
            || file.take(end - start).read_to_end(&mut bytes).is_err()
        {
            return vec![];
        }
        // Começou no meio de uma linha: essa não serve.
        let first = match bytes.iter().position(|b| *b == b'\n') {
            Some(at) if start > 0 => at + 1,
            _ => 0,
        };
        split(&bytes[first..])
    }
}

fn split(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .filter(|line| !line.is_empty())
        .map(|line| text(&line[..line.len().min(MAX_LINE)]))
        .collect()
}

/// Os programas em Delphi escrevem no alfabeto do Windows; o Java, em UTF-8.
fn text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|b| *b as char).collect(),
    }
}

const PAY_CONFIG: &str = r"Conf\webPostoPayServer.properties";
const PAY_PORT: u16 = 8080;
/// De quanto em quanto tempo se pergunta a versão ao Pay, e enquanto ele não disse.
const ASK_AGAIN: Duration = Duration::from_secs(15 * 60);
const ASK_SOON: Duration = Duration::from_secs(60);
const PDV_CONFIG: &str = r"Conf\PDV.ini";

/// Só a porta sai deste arquivo: ele também guarda a senha do banco.
fn pay_port(root: &Path) -> Option<u16> {
    let config = std::fs::read(join(root, PAY_CONFIG)).ok()?;
    Some(server_port(&String::from_utf8_lossy(&config)))
}

/// `server.port=8080`, com `=`, `:` ou espaço no meio. Vale a última; sem nenhuma, a de fábrica.
fn server_port(config: &str) -> u16 {
    config
        .lines()
        .filter_map(|line| {
            let value = line.trim().strip_prefix("server.port")?;
            let value =
                value.trim_start_matches(|c: char| c.is_whitespace() || c == '=' || c == ':');
            value.trim().parse().ok().filter(|port| *port != 0)
        })
        .next_back()
        .unwrap_or(PAY_PORT)
}

/// O programa do caixa, na raiz ou numa pasta dela. A dos registros fica de fora: tem arquivo demais.
fn pdv_program(root: &Path) -> Option<PathBuf> {
    const NAME: &str = "QualityPDV_PAF.exe";
    let here = root.join(NAME);
    if here.is_file() {
        return Some(here);
    }
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter(|entry| !entry.file_name().eq_ignore_ascii_case("LOG"))
        .map(|entry| entry.path().join(NAME))
        .find(|file| file.is_file())
}

/// O arquivo de um programa na pasta `Services`, esteja ele instalado no Windows ou não.
fn loose_program(root: &Path, part: &Part) -> Option<PathBuf> {
    let wanted = |path: &PathBuf| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| part.programs.iter().any(|p| name.eq_ignore_ascii_case(p)))
    };
    let inside = |folder: &Path| {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect::<Vec<_>>()
    };
    let first = inside(&root.join("Services"));
    first
        .iter()
        // A pasta com o nome dele é o costume da Quality. As outras não se abrem: têm arquivo demais.
        .filter(|folder| {
            folder
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    part.programs
                        .iter()
                        .any(|p| p.trim_end_matches(".exe").eq_ignore_ascii_case(name))
                })
        })
        .flat_map(|folder| inside(folder))
        .chain(first.iter().cloned())
        .find(|path| wanted(path) && path.is_file())
}

fn configs_in(folder: &Path) -> Vec<String> {
    let mut found: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|path| {
            path.extension().map_or(false, |e| {
                ["ini", "properties", "conf", "cfg"]
                    .iter()
                    .any(|k| e.eq_ignore_ascii_case(k))
            })
        })
        .map(|path| shown(&path))
        .take(30)
        .collect();
    found.sort_by_key(|path| path.to_lowercase());
    found
}

fn join(root: &Path, name: &str) -> PathBuf {
    name.split('\\')
        .fold(root.to_owned(), |path, piece| path.join(piece))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Fake {
        root: PathBuf,
        states: HashMap<&'static str, State>,
        automatic: bool,
        updating: bool,
        /// O que acontece depois de mandar ligar.
        after: State,
        calls: Vec<String>,
        /// Quem segura a porta, da última olhada para a primeira.
        listeners: Vec<Listener>,
        port_open: bool,
        databases: Vec<Postgres>,
        page: Option<String>,
        /// O arquivo do programa da baixa automática.
        autosale: Option<PathBuf>,
        /// Quantas vezes se abriu um arquivo para saber a versão, ou se perguntou ao Pay.
        read: std::cell::Cell<u32>,
        pdvs: Vec<Load>,
        looks: u32,
        desk: Desk,
    }
    impl Station for Fake {
        fn root(&self) -> Option<PathBuf> {
            self.root.exists().then(|| self.root.clone())
        }
        fn service(&mut self, part: &Part) -> Service {
            Service {
                state: *self.states.get(part.key).unwrap_or(&State::Missing),
                automatic: self.automatic,
            }
        }
        fn start(&mut self, part: &Part) -> Result<(), String> {
            self.calls.push(format!("start {}", part.key));
            self.states.insert(part.key, self.after);
            Ok(())
        }
        fn kill(&mut self, part: &Part) -> Result<(), String> {
            self.calls.push(format!("kill {}", part.key));
            self.states.insert(part.key, State::Stopped);
            Ok(())
        }
        fn updating(&mut self) -> bool {
            self.updating
        }
        fn program(&mut self, part: &Part) -> Option<PathBuf> {
            self.autosale.clone().filter(|_| part.key == AUTOSALE)
        }
        fn file_version(&self, file: &Path) -> Option<String> {
            self.read.set(self.read.get() + 1);
            std::fs::read_to_string(file).ok()
        }
        fn pay_page(&self, _: u16) -> Option<String> {
            self.read.set(self.read.get() + 1);
            self.page.clone()
        }
        fn databases(&mut self) -> Vec<Postgres> {
            self.databases.clone()
        }
        fn reload_database(&mut self, database: &Postgres) -> Result<(), String> {
            self.calls.push(format!("reload {}", database.port));
            Ok(())
        }
        fn listener(&mut self, _: u16) -> Option<Listener> {
            self.listeners.pop()
        }
        fn end_process(&mut self, pid: u32) -> Result<(), String> {
            self.calls.push(format!("end {pid}"));
            Ok(())
        }
        fn firewall(&mut self) -> Firewall {
            let rule = "v2|Action=Allow|Active=TRUE|Dir=In|Protocol=6|LPort=8080|Name=x|";
            Firewall {
                pay: None,
                on: vec!["Private"],
                rules: self
                    .port_open
                    .then(|| rule.to_owned())
                    .into_iter()
                    .collect(),
            }
        }
        fn open_port(&mut self, port: u16) -> Result<(), String> {
            self.calls.push(format!("open {port}"));
            self.port_open = true;
            Ok(())
        }
        fn antivirus(&mut self) -> Antivirus {
            Antivirus::default()
        }
        fn trust_services(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn breath(&self) -> Duration {
            Duration::ZERO
        }
        fn pdv_loads(&mut self) -> Vec<Load> {
            self.looks += 1;
            self.pdvs.clone()
        }
        fn desk(&mut self) -> Desk {
            self.desk.clone()
        }
    }

    const LOG: &str = "LOG/webPostoLeituraAutomacao/webPostoLeituraAutomacao.log";

    fn watcher(name: &str) -> Watcher<Fake> {
        let root = std::env::temp_dir().join(format!("ao-lado-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for file in [LOG, "LOG/QualityPDV_PAF/QualityPDV_PAF.log"] {
            std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            std::fs::write(
                root.join(file),
                "2026-12-30 10:00:00.000 antes do vigia: erro\r\n",
            )
            .unwrap();
        }
        let mut watcher = Watcher::new(Fake {
            root,
            states: HashMap::from([("pumps", State::Running), ("pdv", State::Running)]),
            automatic: true,
            updating: false,
            after: State::Running,
            calls: vec![],
            listeners: vec![],
            port_open: false,
            databases: vec![],
            page: None,
            autosale: None,
            read: Default::default(),
            pdvs: vec![],
            looks: 0,
            desk: Desk::default(),
        });
        watcher.delivered(orders(None));
        watcher
    }

    fn orders(follow: Option<&str>) -> Orders {
        let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        Orders {
            catalog: Some(Catalog {
                version: 7,
                rules: vec![Rule {
                    id: "missing-in-database".into(),
                    parts: vec![],
                    all: words(&["libpq", "does not exist"]),
                    none: words(&["prepared statement"]),
                    shot: false,
                }],
                ignore: words(&["remove conexao", "falha de comunicacao com o bico"]),
                suspect: words(&["erro", "falha", "exception"]),
                answers: vec![Rule {
                    id: "eztech".into(),
                    parts: words(&["pumps"]),
                    all: words(&["= object_does_not_exist_result"]),
                    none: vec![],
                    shot: false,
                }],
            }),
            guard: true,
            gauge: true,
            autosale: true,
            follow: follow.map(str::to_owned),
        }
    }

    fn write(w: &Watcher<Fake>, file: &str, bytes: &[u8]) {
        let path = w.station.root.join(file);
        let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    const MISSING: &str = "ServicoGerouException - EPgNativeException: [FireDAC][Phys][PG][libpq] ERROR: relation \"cartao_nao_cadastrado_seq\" does not exist";

    const PDV_LOG: &str = "LOG/QualityPDV_PAF/QualityPDV_PAF.log";

    fn pdv_load(w: &Watcher<Fake>, pid: u32, gdi: u32) -> Load {
        let inside = w.station.root.join("QualityPDV_PAF.exe");
        Load {
            pid,
            path: inside.to_string_lossy().into_owned(),
            open_for: 3_600,
            gdi: Some(gdi),
            user: Some(200),
            handles: Some(800),
            memory: Some(1 << 28),
            gdi_limit: 10_000,
            user_limit: 10_000,
        }
    }

    #[test]
    fn o_erro_de_desenho_do_pdv_leva_os_numeros_e_os_passos() {
        let mut w = watcher("pdv-trava");
        let mut with = orders(None);
        with.catalog.as_mut().unwrap().rules.push(Rule {
            id: "screen-resources".into(),
            parts: vec!["pdv".into()],
            all: vec!["out of system resources".into()],
            none: vec![],
            shot: true,
        });
        w.delivered(with);
        let mine = pdv_load(&w, 7, 9_990);
        let copy = Load {
            pid: 8,
            path: r"D:\Copia\QualityPDV_PAF.exe".into(),
            ..mine.clone()
        };
        w.station.pdvs = vec![
            Load {
                gdi: Some(3_000),
                ..mine.clone()
            },
            copy,
        ];
        let now = Instant::now();
        let told = w.look(now).unwrap().pdv_load.unwrap();
        assert_eq!(told.readings.len(), 1, "a cópia fora da pasta não conta");
        assert_eq!(told.shots, []);
        // Numa volta logo depois não se pergunta de novo ao Windows.
        w.delivered(orders_keep());
        assert_eq!(
            w.look(now + Duration::from_secs(10)).unwrap().pdv_load,
            None
        );
        assert_eq!(w.station.looks, 1);

        w.station.pdvs = vec![mine];
        let block = [
            "Tform_principal.tmrTempoTimer",
            "Exceção.........: Out of system resources",
            "Classe Exceção..: EOutOfResources",
            "Formulário......: form_principal_pdvnovo",
            "Cliente JOSE DA SILVA",
        ];
        for line in block {
            write(
                &w,
                PDV_LOG,
                format!("2027-01-02 10:13:17.100 {line}\r\n").as_bytes(),
            );
        }
        let report = w.look(now + Duration::from_secs(20)).unwrap();
        let shots = report.pdv_load.clone().unwrap().shots;
        assert_eq!(shots.len(), 2, "o erro, e perto do limite");
        assert!(shots
            .iter()
            .all(|s| s.load.as_ref().unwrap().gdi == Some(9_990)));
        assert!(shots.iter().any(|s| s.why == "screen-resources"));
        assert_eq!(
            shots[1].steps,
            [
                "Tform_principal.tmrTempoTimer",
                "excecao: out of system resources",
                "classe excecao: EOutOfResources",
                "formulario: form_principal_pdvnovo",
            ]
        );
        let sent = serde_json::to_string(&report).unwrap();
        assert!(sent.contains(r#""pdvLoad""#) && sent.contains(r#""gdiLimit":10000"#));
        assert!(!sent.contains("JOSE") && !sent.contains("path"), "{sent}");
        // Sem resposta do servidor, a prova fica para a próxima.
        let again = w.look(now + Duration::from_secs(30)).unwrap();
        assert_eq!(again.pdv_load.unwrap().shots.len(), 2);
    }

    /// O servidor respondeu, e o catálogo é o mesmo.
    fn orders_keep() -> Orders {
        Orders {
            catalog: None,
            ..orders(None)
        }
    }

    #[test]
    fn diz_de_que_pdv_e_a_nota_que_falhou() {
        let mut w = watcher("nota");
        let (fiscal, pay) = (
            "LOG/webPostoFiscalServer/webPostoFiscalServer.log",
            "LOG/webPostoPayServer/spring.log",
        );
        for file in [fiscal, pay] {
            std::fs::create_dir_all(w.station.root.join(file).parent().unwrap()).unwrap();
            std::fs::write(w.station.root.join(file), "").unwrap();
        }
        w.station.states.insert("fiscal", State::Running);
        w.station.states.insert("pay", State::Running);
        w.catalog.rules.push(Rule {
            id: "missing-csc".into(),
            parts: vec!["fiscal".into()],
            all: vec!["csc nao configurado".into()],
            none: vec![],
            shot: false,
        });
        let now = Instant::now();
        w.look(now);
        write(&w, pay, b"2027-01-02T11:28:10.083-03:00 TRACE 1 --- [exec-9] o.s.web.servlet.DispatcherServlet : POST \"/fiscal/emitir\", headers={pdv_idq:[101], pdv_referencia:[004]}\r\n");
        for line in [
            r#"2027-01-02 11:28:10.387 Pacote Entrada:{"cd_pedido":"1"}"#,
            r#"2027-01-02 11:28:10.387 Pacote Entrada-token:{"tok_CD_PDV":101}"#,
            "2027-01-02 11:28:10.509 Funcao:ENVIAR Classe:Exception Erro: CSC nao configurado!",
            "2027-01-02 11:28:40.000 ServicoGerouException - Exception: CSC nao configurado!",
        ] {
            write(&w, fiscal, format!("{line}\r\n").as_bytes());
        }
        let report = serde_json::to_value(w.look(now).unwrap()).unwrap();
        let pdvs: Vec<_> = report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["rule"] == "missing-csc")
            .map(|f| f["pdv"].clone())
            .collect();
        assert_eq!(pdvs, [serde_json::json!("004"), serde_json::Value::Null]);
        assert!(
            !report.to_string().contains("101"),
            "o código interno fica lá"
        );
    }

    #[test]
    fn acha_a_tabela_que_falta_e_conta_uma_vez_por_acontecimento() {
        let mut w = watcher("tabela");
        let now = Instant::now();
        assert!(
            w.look(now).unwrap().findings.is_empty(),
            "o passado não conta"
        );
        for at in ["17:50:55", "17:50:55", "18:00:30"] {
            write(
                &w,
                LOG,
                format!("2026-12-30 {at}.237 {MISSING}\r\n").as_bytes(),
            );
        }
        let report = w.look(now).unwrap();
        assert_eq!(report.findings.len(), 1);
        let found = &report.findings[0];
        assert_eq!((found.part, found.count), ("pumps", 2));
        assert_eq!(found.subject, "cartao_nao_cadastrado_seq");
        assert_eq!(found.last_at, "2026-12-30 18:00:30");
        // A API não respondeu: vai de novo. Respondeu: não repete.
        assert_eq!(w.look(now).unwrap().findings.len(), 1);
        w.delivered(orders(None));
        assert!(w.look(now).unwrap().findings.is_empty());
    }

    #[test]
    fn a_resposta_do_concentrador_vem_do_registro_e_conta_em_segundos() {
        const REPLY: &[u8] =
            b"2020-01-01 00:00:00.000 Retorno:2 = OBJECT_DOES_NOT_EXIST_RESULT: O objeto\r\n";
        let mut w = watcher("resposta");
        let start = Instant::now();
        let at = |w: &mut Watcher<Fake>, seconds| {
            let report = w.look(start + Duration::from_secs(seconds)).unwrap();
            report.parts[0].answered.clone()
        };
        assert_eq!(at(&mut w, 0), None);
        // Escrever não é responder: a linha de falha também escreve.
        write(
            &w,
            LOG,
            b"2026-12-30 18:00:00.000 Retorno:-7 = CONNECTION_BROKEN\r\n",
        );
        assert_eq!(at(&mut w, 10), None);
        // No PDV a mesma frase não diz nada das bombas, e o relógio errado do posto não atrapalha.
        write(&w, "LOG/QualityPDV_PAF/QualityPDV_PAF.log", REPLY);
        assert_eq!(at(&mut w, 20), None);
        write(&w, LOG, REPLY);
        let answer = |ago| {
            Some(Answer {
                by: "eztech".into(),
                ago,
            })
        };
        assert_eq!(at(&mut w, 30), answer(0));
        assert_eq!(at(&mut w, 95), answer(65));
    }

    #[test]
    fn conta_que_esta_atualizando_e_catalogo_antigo_nao_quebra() {
        let mut w = watcher("atualizando");
        assert!(!w.look(Instant::now()).unwrap().updating);
        w.station.updating = true;
        assert!(w.look(Instant::now()).unwrap().updating);
        let old = r#"{"version":1,"rules":[],"ignore":[],"suspect":[]}"#;
        assert!(serde_json::from_str::<Catalog>(old)
            .unwrap()
            .answers
            .is_empty());
    }

    #[test]
    fn rotina_nao_vira_alerta_e_o_desconhecido_vai_sem_dado_de_cliente() {
        let mut w = watcher("ruido");
        let now = Instant::now();
        w.look(now);
        write(
            &w,
            LOG,
            "2026-12-30 18:00:00.000 ERRO->conexao_banco - Remove conexao\r\n".as_bytes(),
        );
        // Em Windows-1252, como o Delphi escreve.
        write(
            &w,
            LOG,
            b"2026-12-30 18:00:00.000 Enviar Falha de Comunica\xe7\xe3o com o Bico!\r\n",
        );
        write(&w, LOG, b"2026-12-30 18:00:00.000 Script nao executado [libpq] ERROR: column \"a_b\" already exists\r\n");
        assert!(w.look(now).unwrap().findings.is_empty());
        write(
            &w,
            LOG,
            b"2026-12-30 18:00:01.000 Falha nova do cliente 'MARIA' cpf 12345678900 senha=abc\r\n",
        );
        let report = w.look(now).unwrap();
        assert_eq!(report.findings[0].rule, "unknown");
        assert_eq!(
            report.findings[0].subject,
            "Falha nova do cliente '' cpf # senha=***"
        );
        assert_eq!(
            report.findings[0].sample.as_deref(),
            Some("Falha nova do cliente 'MARIA' cpf ###### senha=***")
        );
    }

    #[test]
    fn o_desconhecido_leva_a_ultima_linha_com_os_numeros_e_sem_o_corpo() {
        let mut w = watcher("exemplo");
        let now = Instant::now();
        w.look(now);
        for line in [
            "2026-12-30 18:00:01.000 Excecao: External exception C0000005",
            "2026-12-30 18:00:02.000 Excecao: External exception C0000006",
            "2026-12-30 18:00:03.000 Erro novo 7:{\"nome\":\"MARIA\"}",
        ] {
            write(&w, LOG, format!("{line}\r\n").as_bytes());
        }
        let found = w.look(now).unwrap().findings;
        let told: Vec<_> = found
            .iter()
            .map(|f| (f.subject.as_str(), f.sample.as_deref().unwrap(), f.count))
            .collect();
        assert_eq!(
            told,
            [
                (
                    "Excecao: External exception C#",
                    "Excecao: External exception C0000006",
                    2
                ),
                ("Erro novo #:{", "Erro novo 7:{", 1),
            ]
        );
    }

    #[test]
    fn linha_de_rotina_do_pay_so_diz_o_nome_da_regra() {
        let note = |line: &str| {
            let mut findings = vec![];
            let catalog = Catalog {
                rules: vec![Rule {
                    id: "card".into(),
                    parts: vec![],
                    all: vec!["nao.encontrada".into()],
                    none: vec![],
                    shot: false,
                }],
                suspect: vec!["exception".into()],
                ..Catalog::default()
            };
            note(
                &mut findings,
                &catalog,
                "pay",
                line,
                &fold(line),
                "",
                Emitter::Unsaid,
                &mut None,
            );
            findings.pop()
        };
        let at = "2026-12-30T18:00:01.000-03:00";
        assert!(note(&format!("{at} TRACE 1 --- Exception [\"MARIA\"]")).is_none());
        assert!(note(&format!("{at} DEBUG 1 --- Exception")).is_none());
        let known = note(&format!("{at} DEBUG 1 --- \"a_b\" nao.encontrada")).unwrap();
        assert_eq!((known.rule.as_str(), known.subject.as_str()), ("card", ""));
        let error = note(&format!("{at} ERROR 1 --- Exception em DEBUG")).unwrap();
        assert_eq!(error.rule, "unknown");
    }

    #[test]
    fn numero_comum_aparece() {
        for line in [
            "External exception C0000006",
            "External exception C000001D",
            "External exception C0000005",
            "Access violation at address 00C40912. Read of address 00000000",
            "Nota 000123456 serie 12 valor 1234567,89",
            "Chave 26270112345678000199650010001234561001234567",
            "Servidor 192.168.100.200:5432, erro 12002",
            "CNPJ 12.345.678/0001-95 e 12345678000195",
            "Boleto 846700000017435900240209024050002435842210108119",
            "CSC nao configurado!",
            "codcartao_nao_cadastrado 1234567",
        ] {
            assert_eq!(cover(line), line);
        }
    }

    #[test]
    fn cpf_cartao_e_chave_de_servico_ficam_cobertos() {
        for (line, covered) in [
            ("cliente 529.982.247-25 pagou", "cliente ###### pagou"),
            ("cliente 52998224725 pagou", "cliente ###### pagou"),
            (
                "\"cli_ds_cpf\":\"11122233344\"",
                "\"cli_ds_cpf\":\"######\"",
            ),
            ("<CPF>11122233344</CPF>", "<CPF>######</CPF>"),
            ("lido 4111111111111111.", "lido ######."),
            ("lido 4111 1111 1111 1111 ok", "lido ###### ok"),
            ("CSC: ABC-123", "CSC: ***"),
            (
                "[NFCE - CSC(Codigo de Seguranca do Contribuinte)] = ABC123",
                "[NFCE - CSC(Codigo de Seguranca do Contribuinte)] = ***",
            ),
            ("api_key=abc123 fim", "api_key=*** fim"),
            ("Authorization: Bearer abc.def", "Authorization: *** ***"),
            (
                "Authorization: Basic dXN1YXJpbw==",
                "Authorization: *** ***",
            ),
        ] {
            assert_eq!(cover(line), covered);
            assert!(!sample(&format!("2026-12-30 18:00:00.000 {line}")).contains("1122233"));
        }
    }

    #[test]
    fn venda_na_tela_se_ve_na_hora_de_conferir() {
        let mut w = watcher("tela");
        let start = Instant::now();
        let now = start + Duration::from_secs(3_600);
        w.look(start);
        assert_eq!(w.look(now).unwrap().quiet, 3_600);
        let inside = w.station.root.join("QualityPDV_PAF.exe");
        w.station.desk.windows = vec![crate::activity::Window {
            path: inside.to_string_lossy().into_owned(),
            class: "Tform_visualizacao_venda".into(),
            inside: true,
        }];
        // Sem outra volta do vigia: a última conferência olha a tela de novo.
        let (quiet, sign) = w.quiet_for(now, true);
        assert_eq!((quiet, sign), (Duration::ZERO, Some(Sign::Selling)));
        let report = serde_json::to_string(&w.look(now).unwrap()).unwrap();
        assert!(
            report.contains(r#""quiet":0,"quietAfter":"selling""#),
            "{report}"
        );
        // De uma cópia fora da pasta, não conta.
        w.station.desk.windows[0].path = r"D:\Copia\QualityPDV_PAF.exe".into();
        let later = now + Duration::from_secs(60);
        assert_eq!(w.quiet_for(later, false).0.as_secs(), 60);
    }

    #[test]
    fn venda_zera_o_sossego_e_a_rotina_nao() {
        let mut w = watcher("sossego");
        let start = Instant::now();
        let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
        // De antes de olhar não se sabe.
        assert_eq!(w.look(start).unwrap().quiet, 0);
        write(&w, LOG, b"2026-12-30 03:00:00.000 vStatusNovo =LLLL\n");
        assert_eq!(w.look(at(20)).unwrap().quiet, 20 * 60);
        write(
            &w,
            LOG,
            b"2026-12-30 03:01:00.000 SQL-INSERT: INSERT INTO abastecimentos (controle) VALUES (1)\n",
        );
        assert_eq!(w.look(at(21)).unwrap().quiet, 0);
        assert_eq!(w.look(at(40)).unwrap().quiet, 19 * 60);
        let pdv = "LOG/QualityPDV_PAF/QualityPDV_PAF.log";
        write(&w, pdv, b"2026-12-30 03:30:00.000 Abriu o caixa\n");
        w.look(at(41));
        let (quiet, sign) = w.quiet_for(at(42), false);
        assert_eq!((quiet.as_secs(), sign), (60, Some(Sign::Unsure)));
    }

    #[test]
    fn linha_pela_metade_espera_e_registro_que_recomeca_e_lido_do_inicio() {
        let mut w = watcher("metade");
        let now = Instant::now();
        w.look(now);
        write(&w, LOG, b"2026-12-30 18:00:00.000 Falha no");
        assert!(w.look(now).unwrap().findings.is_empty());
        write(&w, LOG, b" motor\r\n");
        assert_eq!(w.look(now).unwrap().findings[0].subject, "Falha no motor");
        w.delivered(orders(None));
        std::fs::write(
            w.station.root.join(LOG),
            "2026-12-30 19:00:00.000 Falha dois\r\n",
        )
        .unwrap();
        assert_eq!(w.look(now).unwrap().findings[0].subject, "Falha dois");
    }

    #[test]
    fn o_integra_troca_de_arquivo_a_cada_hora() {
        let mut w = watcher("integra");
        w.station.states.insert("cloud", State::Running);
        let day = w.station.root.join("LOG/Integra/2026/12/30");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("LogIntegraWeb2026123017.txt"), "velho\n").unwrap();
        let now = Instant::now();
        w.look(now);
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(
            day.join("LogIntegraWeb2026123018.txt"),
            "2026-12-30 18:00:00.000 Falha de envio\n",
        )
        .unwrap();
        assert_eq!(w.look(now).unwrap().findings[0].part, "cloud");
    }

    const HOURS: &str = "LOG/webPostoLeituraAutomacao";

    /// Um posto em que a leitura das bombas grava um arquivo por hora.
    fn hourly(name: &str) -> Watcher<Fake> {
        let w = watcher(name);
        std::fs::remove_file(w.station.root.join(LOG)).unwrap();
        w
    }

    /// Acrescenta, criando a pasta. `minute` é a data do arquivo.
    fn append(w: &Watcher<Fake>, file: &str, text: &str, minute: u64) {
        let path = w.station.root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
        let at = Duration::from_secs(1_798_000_000 + minute * 60);
        file.set_modified(SystemTime::UNIX_EPOCH + at).unwrap();
    }

    fn told(w: &mut Watcher<Fake>) -> Vec<String> {
        let lines = w.look(Instant::now()).unwrap().lines;
        lines.iter().map(|line| line[19..].to_owned()).collect()
    }

    #[test]
    fn a_leitura_em_pastas_atravessa_a_hora_o_dia_e_o_ano() {
        let mut w = hourly("pastas");
        let hour = |folder: &str, name: &str| {
            format!("{HOURS}/{folder}/webPostoLeituraAutomacao_{name}.txt")
        };
        let (ten, eleven) = (
            hour("2026/12/31", "2026123122"),
            hour("2026/12/31", "2026123123"),
        );
        let (new_year, nine) = (hour("2027/01/01", "2027110"), hour("2027/01/01", "2027119"));
        let after_nine = hour("2027/01/01", "20271110");
        append(&w, &ten, "2026-12-31 22:59:00.000 velha\r\n", 0);
        w.delivered(orders(Some("pumps")));
        // Quem abre vê o que já estava escrito, uma vez só.
        assert_eq!(told(&mut w), Vec::<String>::new());
        w.opened = true;
        assert_eq!(told(&mut w), [".000 velha"]);
        append(
            &w,
            &ten,
            "2026-12-31 22:59:59.000 fim da hora\r\n2026-12-31 22:59:59.500 sem",
            1,
        );
        append(&w, &eleven, "2026-12-31 23:00:00.000 onze\r\n", 2);
        assert_eq!(told(&mut w), [".000 fim da hora", ".500 sem", ".000 onze"]);
        assert_eq!(told(&mut w), Vec::<String>::new());
        append(&w, &eleven, "2026-12-31 23:59:59.000 fim do ano\r\n", 3);
        append(&w, &new_year, "2027-01-01 00:00:00.000 ano novo\r\n", 4);
        assert_eq!(told(&mut w), [".000 fim do ano", ".000 ano novo"]);
        append(&w, &nine, "2027-01-01 09:00:00.000 nove\r\n", 5);
        assert_eq!(told(&mut w), [".000 nove"]);
        append(&w, &after_nine, "2027-01-01 10:00:00.000 dez\r\n", 6);
        assert_eq!(told(&mut w), [".000 dez"]);
        // O fuso foi acertado e a hora voltou.
        append(&w, &nine, "2027-01-01 09:00:01.000 nove de novo\r\n", 7);
        assert_eq!(told(&mut w), [".000 nove de novo"]);
        append(
            &w,
            &after_nine,
            "2027-01-01 10:00:01.000 dez de novo\r\n",
            8,
        );
        assert_eq!(told(&mut w), [".000 dez de novo"]);
        // Apagaram o mais novo: o de antes não é novidade.
        std::fs::remove_file(w.station.root.join(&after_nine)).unwrap();
        std::fs::remove_file(w.station.root.join(&nine)).unwrap();
        assert_eq!(told(&mut w), Vec::<String>::new());
        std::fs::remove_dir_all(w.station.root.join(HOURS)).unwrap();
        assert_eq!(told(&mut w), Vec::<String>::new());
    }

    #[test]
    fn a_leitura_em_pastas_tem_erro_e_trava_como_a_outra() {
        let mut w = hourly("pastas-erro");
        let file = format!("{HOURS}/2027/01/01/webPostoLeituraAutomacao_20271123.txt");
        append(&w, &file, "2027-01-01 23:00:00.000 Falha antiga\r\n", 0);
        let start = Instant::now();
        assert!(w.look(start).unwrap().findings.is_empty());
        append(&w, &file, "2027-01-01 23:11:30.959 Falha no motor\r\n", 1);
        let report = after(&mut w, start, 10);
        assert_eq!(report.findings.len(), 1);
        assert_eq!(
            report.parts[0].last_line_at.as_deref(),
            Some("2027-01-01 23:11:30")
        );
        assert!(!after(&mut w, start, 300).parts[0].silent);
        assert!(after(&mut w, start, 320).parts[0].silent);
        assert_eq!(w.station.calls, ["kill pumps", "start pumps"]);
    }

    #[test]
    fn a_sobra_de_outra_versao_nao_ganha_do_registro_vivo() {
        let mut w = watcher("sobra");
        let old = format!("{HOURS}/2026/11/01/webPostoLeituraAutomacao_20261111.txt");
        append(&w, &old, "2026-11-01 01:00:00.000 Falha da sobra\r\n", 0);
        w.delivered(orders(Some("pumps")));
        append(
            &w,
            LOG,
            "2026-12-30 18:00:00.000 Versao Servico:26.06.5.1\r\n",
            1,
        );
        // Abrindo, aparece o vivo.
        assert!(told(&mut w).iter().all(|line| !line.contains("sobra")));
        append(
            &w,
            LOG,
            "2026-12-30 18:00:01.000 Versao Servico:26.06.5.1\r\n",
            2,
        );
        assert_eq!(told(&mut w).len(), 1);
        // No instante em que ele fecha em zip, só existe a sobra.
        std::fs::remove_file(w.station.root.join(LOG)).unwrap();
        let report = w.look(Instant::now()).unwrap();
        assert!(report.lines.is_empty() && report.findings.is_empty());
        assert_eq!(report.parts[0].version.as_deref(), Some("26.06.5.1"));
        append(&w, LOG, "2026-12-30 18:00:02.000 recomecou\r\n", 3);
        assert_eq!(told(&mut w), [".000 recomecou"]);
        // Sobra com data do futuro, de um relógio que esteve errado.
        append(&w, &old, "", 9_000);
        append(&w, LOG, "2026-12-30 18:00:03.000 segue\r\n", 4);
        assert_eq!(told(&mut w), [".000 segue"]);
    }

    #[test]
    fn o_posto_atualiza_e_o_registro_muda_de_lugar() {
        let mut w = watcher("muda");
        w.delivered(orders(Some("pumps")));
        told(&mut w);
        append(
            &w,
            LOG,
            "2026-12-30 18:00:00.000 Versao Servico:26.06.5.1\r\n",
            1,
        );
        assert_eq!(told(&mut w).len(), 1);
        let hour = format!("{HOURS}/2026/12/30/webPostoLeituraAutomacao_2026123018.txt");
        append(&w, LOG, "2026-12-30 18:10:00.000 ultima\r\n", 2);
        append(&w, &hour, "2026-12-30 18:12:00.000 primeira\r\n", 3);
        let report = w.look(Instant::now()).unwrap();
        let lines: Vec<_> = report.lines.iter().map(|line| &line[24..]).collect();
        assert_eq!(lines, ["ultima", "primeira"]);
        assert_eq!(report.parts[0].version, None, "a versão era a de antes");
        w.delivered(orders(None));
        w.delivered(orders(Some("pumps")));
        assert_eq!(told(&mut w), [".000 primeira"]);
        // E volta: o que já se leu do primeiro não se repete.
        append(&w, LOG, "2026-12-30 19:00:00.000 voltou\r\n", 4);
        assert_eq!(told(&mut w), [".000 voltou"]);
    }

    #[test]
    fn ao_vivo_so_manda_a_parte_pedida_e_cobre_os_numeros() {
        let mut w = watcher("vivo");
        let now = Instant::now();
        w.look(now);
        w.delivered(orders(Some("pumps")));
        write(&w, LOG, b"2026-12-30 18:00:00.123 Cartao:98765432 cpf 123.456.789-00 valor 50,00 token: xyz\r\n");
        write(&w, LOG, b"2026-12-30 18:00:01.000 UPDATE nfce SET xml = '<?xml version=1><CPF>12345678900</CPF>\r\n");
        write(
            &w,
            "LOG/QualityPDV_PAF/QualityPDV_PAF.log",
            b"2026-12-30 18:00:00.000 outra parte\r\n",
        );
        let lines = w.look(now).unwrap().lines;
        assert_eq!(
            lines,
            [
                "2026-12-30 10:00:00.000 antes do vigia: erro",
                "2026-12-30 18:00:00.123 Cartao:###### cpf ###### valor 50,00 token: ***",
                "2026-12-30 18:00:01.000 UPDATE nfce SET xml = '[nota]",
            ]
        );
        // O histórico vai uma vez, na abertura.
        w.delivered(orders(Some("pumps")));
        write(&w, LOG, b"2026-12-30 18:00:02.000 nova\r\n");
        assert_eq!(w.look(now).unwrap().lines, ["2026-12-30 18:00:02.000 nova"]);
    }

    fn after(w: &mut Watcher<Fake>, start: Instant, seconds: u64) -> Report {
        w.look(start + Duration::from_secs(seconds)).unwrap()
    }

    #[test]
    fn parado_liga_depois_da_folga() {
        let mut w = watcher("parado");
        let start = Instant::now();
        w.station.states.insert("pumps", State::Stopped);
        after(&mut w, start, 0);
        after(&mut w, start, 50);
        assert!(w.station.calls.is_empty());
        let report = after(&mut w, start, 61);
        assert_eq!(w.station.calls, ["start pumps"]);
        assert_eq!(
            (report.actions[0].what, report.actions[0].ok),
            ("started", true)
        );
    }

    #[test]
    fn preso_em_iniciando_mata_e_liga() {
        let mut w = watcher("preso");
        let start = Instant::now();
        w.station.states.insert("pumps", State::Starting);
        after(&mut w, start, 0);
        after(&mut w, start, 80);
        assert!(w.station.calls.is_empty());
        after(&mut w, start, 91);
        assert_eq!(w.station.calls, ["kill pumps", "start pumps"]);
    }

    #[test]
    fn desiste_depois_de_tres_e_avisa() {
        let mut w = watcher("desiste");
        w.station.after = State::Stopped;
        w.station.states.insert("pumps", State::Stopped);
        let start = Instant::now();
        let mut last = None;
        for i in 0..60 {
            last = Some(after(&mut w, start, i * 10));
        }
        assert_eq!(w.station.calls.len(), 3);
        assert!(last.unwrap().parts[0].gave_up);
        // Quem pede não espera a vez.
        w.restart("pumps").unwrap();
        assert_eq!(w.station.calls.len(), 4);
    }

    #[test]
    fn nao_liga_no_meio_da_atualizacao_nem_o_que_foi_desligado_de_proposito() {
        for (updating, automatic, guard) in [
            (true, true, true),
            (false, false, true),
            (false, true, false),
        ] {
            let mut w = watcher("respeita");
            w.station.updating = updating;
            w.station.automatic = automatic;
            w.guard = guard;
            w.station.states.insert("pumps", State::Stopped);
            let start = Instant::now();
            for i in 0..30 {
                after(&mut w, start, i * 10);
            }
            assert!(w.station.calls.is_empty());
        }
    }

    const PULSER: &str = "LOG/PulserWeb/PulserWeb.log";

    fn with_gauge(name: &str) -> Watcher<Fake> {
        let mut w = watcher(name);
        w.station.states.insert(GAUGE, State::Running);
        let file = w.station.root.join(PULSER);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
        w
    }

    #[test]
    fn o_medidor_so_vai_para_servidor_que_o_entende() {
        let mut w = with_gauge("medidor-antigo");
        let start = Instant::now();
        let has = |r: &Report| r.parts.iter().any(|p| p.key == GAUGE) && r.gauge.is_some();
        assert!(has(&after(&mut w, start, 0)));
        // Parou, e o vigia religou. Antes de contar, o servidor voltou a um de antes.
        w.station.states.insert(GAUGE, State::Stopped);
        after(&mut w, start, 10);
        let told = w.look(start + Duration::from_secs(80)).unwrap();
        assert_eq!(told.actions.len(), 1);
        w.unheard();
        let old = w.look(start + Duration::from_secs(90)).unwrap();
        assert!(!has(&old) && old.gauge.is_none() && old.actions.is_empty());
        assert!(!serde_json::to_string(&old).unwrap().contains("gauge"));
        w.delivered(Orders {
            gauge: false,
            ..orders(None)
        });
        assert!(!has(&after(&mut w, start, 100)));
        // Agora entende: o que aconteceu ainda chega.
        w.delivered(orders(None));
        let new = w.look(start + Duration::from_secs(110)).unwrap();
        assert!(has(&new));
        assert_eq!(new.actions[0].part, GAUGE);
        // Resposta de servidor antigo não traz o campo.
        let plain: Orders = serde_json::from_str(r#"{"guard":true}"#).unwrap();
        assert!(!plain.gauge);
    }

    #[test]
    fn o_medidor_conta_os_tanques_e_a_versao() {
        let mut w = with_gauge("medidor");
        let start = Instant::now();
        assert_eq!(after(&mut w, start, 0).gauge.unwrap().ago, None);
        let line = b"2027-01-01 22:19:01.000 Versao Atual: 26.06.6.3\r\n2027-01-01 22:19:04.000 Tanque: 1, Nome: TQ1 ET, Produto: 3, Capacidade: 10553, GaugeVolume: 1963,2425, GaugeWaterVolume: 144,1595\r\n2027-01-01 22:19:05.000 ERRO->conexao_banco - Remove conexao\r\n";
        write(&w, PULSER, line);
        after(&mut w, start, 60);
        write(
            &w,
            PULSER,
            b"2027-01-01 22:20:05.000 Continuando a Thead\r\n",
        );
        let report = after(&mut w, start, 90);
        let gauge = report.gauge.unwrap();
        assert_eq!((gauge.ago, gauge.tanks[0].volume), (Some(30), 1963.2425));
        assert_eq!(gauge.tanks[0].at.as_deref(), Some("2027-01-01 22:19:04"));
        let part = report.parts.iter().find(|p| p.key == GAUGE).unwrap();
        assert_eq!(part.version.as_deref(), Some("26.06.6.3"));
        assert!(!part.silent);
        // Dez minutos sem escrever nada: travou, e o vigia reinicia.
        after(&mut w, start, 700);
        assert_eq!(w.station.calls, ["kill gauge", "start gauge"]);
    }

    #[test]
    fn a_baixa_automatica_so_se_olha() {
        let mut w = watcher("baixa");
        w.station.states.insert(AUTOSALE, State::Stopped);
        let program = w
            .station
            .root
            .join("Services/webPostoBaixaAutomatica/webPostoBaixaAutomatica.exe");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "26.06.7.5").unwrap();
        w.station.autosale = Some(program);
        let start = Instant::now();
        let seen = |r: &Report| r.parts.iter().find(|p| p.key == AUTOSALE).cloned();
        // Sem registro: a versão aparece, e a data não se inventa.
        let first = seen(&after(&mut w, start, 0)).unwrap();
        assert_eq!(first.version.as_deref(), Some("26.06.7.5"));
        assert_eq!((first.state, first.last_line_at), (State::Stopped, None));
        // Como se viu num posto em 02/01/2027.
        let log = w
            .station
            .root
            .join("LOG/webPostoBaixaAutomatica/2026/02/06");
        std::fs::create_dir_all(&log).unwrap();
        std::fs::write(
            log.join("webPostoBaixaAutomatica_2026269.txt"),
            "2026-02-06 09:23:32.413 conexao_banco - Criando nova conexao\r\n2026-02-06 09:23:32.488 --> AtualizaEstruturaBanco\r\nsem data\r\n",
        )
        .unwrap();
        for seconds in [10, 100, 1_000, 5_000] {
            let report = after(&mut w, start, seconds);
            let part = seen(&report).unwrap();
            assert_eq!(part.last_line_at.as_deref(), Some("2026-02-06 09:23:32"));
            assert!(!part.silent && !part.gave_up && !part.handling);
            assert!(report.findings.is_empty() && report.actions.is_empty());
        }
        // Ninguém liga, nem quando pedem: ela emite nota.
        assert!(w.restart(AUTOSALE).is_err());
        assert!(w.station.calls.is_empty());
        // Servidor antigo recusaria o relatório inteiro.
        w.unheard();
        assert!(seen(&after(&mut w, start, 5_010)).is_none());
        let plain: Orders = serde_json::from_str(r#"{"guard":true,"gauge":true}"#).unwrap();
        assert!(!plain.autosale);
    }

    #[test]
    fn comando_de_banco_nao_sobe_e_o_erro_dele_diz_a_tabela() {
        const PDV: &str = "LOG/QualityPDV_PAF/QualityPDV_PAF.log";
        let found = |name: &str, lines: &[&str]| {
            let mut w = watcher(name);
            let now = Instant::now();
            w.look(now);
            write(&w, PDV, (lines.join("\r\n") + "\r\n").as_bytes());
            let report = w.look(now).unwrap();
            let all = serde_json::to_string(&report.findings).unwrap();
            assert!(!all.contains("150.75") && !all.contains("MOTIVO"), "{all}");
            let told = report.findings.iter().map(|f| f.subject.clone());
            told.collect::<Vec<_>>()
        };
        const SAVE: &str =
            "2027-01-02 11:20:47.100 INSERT INTO ABASTECIMENTOS (TOTAL, MOTIVO_ERRO) VALUES (150.75, null)";
        // Visto num posto: a palavra ERRO é o nome de uma coluna.
        let fine = [
            SAVE,
            "2027-01-02 11:20:47.120 (Id: 1) abastecimento_pendente",
        ];
        assert!(found("comando-certo", &fine).is_empty());
        let several = [
            SAVE,
            "  , MOTIVO_ERRO = null",
            "2027-01-02 11:20:48.000 Retorno:0",
        ];
        assert!(found("comando-em-linhas", &several).is_empty());
        let dated = [SAVE, "2027-01-02 11:20:47.120 ERRO->Falha ao gravar"];
        assert_eq!(
            found("comando-com-data", &dated),
            ["comando no banco: abastecimentos. Causa: ERRO->Falha ao gravar"]
        );
        // A resposta do PostgreSQL vem sem data, e antes se perdia.
        let plain = [
            SAVE,
            "[FireDAC][Phys][PG][libpq] ERROR: value too long for type",
        ];
        assert_eq!(
            found("comando-sem-data", &plain),
            ["comando no banco: abastecimentos. Causa: [FireDAC][Phys][PG][libpq] ERROR: value too long for type"]
        );
        let apart = [
            "2027-01-02 11:20:47.100 SELECT total FROM pedido",
            "2027-01-02 11:20:47.120 Erro na tela",
        ];
        assert_eq!(found("comando-que-le", &apart), ["Erro na tela"]);
        let inside = ["2027-01-02 11:20:47.100 falha -> update itemped set valor = 150.75"];
        assert_eq!(
            found("comando-no-meio", &inside),
            ["falha -> comando no banco: itemped"]
        );
    }

    #[test]
    fn a_baixa_que_ninguem_instalou_no_windows_tambem_aparece() {
        let mut w = watcher("baixa-solta");
        let start = Instant::now();
        let seen = |r: &Report| r.parts.iter().find(|p| p.key == AUTOSALE).cloned();
        let folder = w.station.root.join("Services/webPostoBaixaAutomatica");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(seen(&after(&mut w, start, 0)).is_none(), "só a pasta");
        // O Windows não diferencia maiúsculas.
        std::fs::write(folder.join("WebPostoBaixaAutomatica.exe"), "26.06.7.5").unwrap();
        let log = w
            .station
            .root
            .join("LOG/WebPostoBaixaAutomatica/2026/02/06");
        std::fs::create_dir_all(&log).unwrap();
        std::fs::write(log.join("x.txt"), "2026-02-06 09:23:32.413 fim\r\n").unwrap();
        for seconds in [10, 5_000] {
            let report = after(&mut w, start, seconds);
            let part = seen(&report).unwrap();
            assert_eq!(part.state, State::Missing);
            assert_eq!(part.version.as_deref(), Some("26.06.7.5"));
            assert_eq!(part.last_line_at.as_deref(), Some("2026-02-06 09:23:32"));
            assert!(!part.silent && !part.gave_up && !part.handling);
            assert!(report.actions.is_empty());
        }
        assert!(w.restart(AUTOSALE).is_err());
        assert!(w.station.calls.is_empty());
        w.unheard();
        assert!(seen(&after(&mut w, start, 5_010)).is_none());
    }

    #[test]
    fn rodando_e_calado_aparece_como_travado() {
        let mut w = watcher("calado");
        let start = Instant::now();
        assert!(!after(&mut w, start, 0).parts[0].silent);
        let report = after(&mut w, start, 301);
        assert!(report.parts[0].silent);
        assert!(!report.parts[1].silent, "o PDV passa a madrugada calado");
        assert!(w.station.calls.is_empty(), "calado só avisa");
        write(&w, LOG, b"2026-12-30 18:00:00.000 lerStatus\r\n");
        assert!(!after(&mut w, start, 310).parts[0].silent);
    }

    #[test]
    fn travado_reinicia_e_so_depois_de_tres_vira_alerta() {
        let mut w = watcher("travado-reinicia");
        let start = Instant::now();
        after(&mut w, start, 0);
        write(&w, LOG, b"2026-12-30 10:00:01.000 lerStatus\r\n");
        after(&mut w, start, 1);
        assert!(w.station.calls.is_empty());
        let report = after(&mut w, start, 310);
        assert_eq!(w.station.calls, ["kill pumps", "start pumps"]);
        assert_eq!(report.actions[0].what, "unstuck");
        assert!(!report.parts[0].gave_up);
        // Religado, tem mais cinco minutos para escrever.
        after(&mut w, start, 400);
        assert_eq!(w.station.calls.len(), 2);
        after(&mut w, start, 720);
        after(&mut w, start, 730);
        after(&mut w, start, 1_040);
        assert_eq!(w.station.calls.len(), 6);
        after(&mut w, start, 1_050);
        let last = after(&mut w, start, 1_360);
        assert_eq!(w.station.calls.len(), 6, "três tentativas e para");
        assert!(last.parts[0].gave_up && !last.parts[0].handling);
    }

    #[test]
    fn calado_que_nunca_escreveu_nao_e_reiniciado() {
        let mut w = watcher("sem-registro");
        let start = Instant::now();
        after(&mut w, start, 0);
        let report = after(&mut w, start, 900);
        assert!(report.parts[0].silent && !report.parts[0].handling);
        assert!(w.station.calls.is_empty());
    }

    #[test]
    fn enquanto_tenta_diz_que_esta_cuidando() {
        let mut w = watcher("cuidando");
        let start = Instant::now();
        w.station.states.insert("pumps", State::Stopped);
        assert!(after(&mut w, start, 0).parts[0].handling);
        w.guard = false;
        assert!(!after(&mut w, start, 1).parts[0].handling);
    }

    #[test]
    fn a_senha_do_certificado_nao_sai_no_registro() {
        for line in [
            "UPDATE empresa SET cha_ds_senha = 'Segredo1', emp_nome = 'X' WHERE id = 1",
            "UPDATE empresa SET cha_ds_senha='Segredo1'",
            r#"{"cha_ds_senha":"Segredo1","id":1}"#,
            r#"{"cha_ds_senha": "Segredo1"}"#,
            "INSERT INTO empresa (id, cha_ds_senha, nome) VALUES (1, 'Segredo1', 'X')",
            "cha_ds_senha: Segredo1",
            "<cha_ds_senha>Segredo1</cha_ds_senha>",
            "UPDATE empresa SET cha_ds_senha = 'com espaço, Segredo1'",
        ] {
            assert!(
                !cover(line).contains("Segredo1"),
                "{line} => {}",
                cover(line)
            );
        }
    }

    #[test]
    fn reconhece_os_instaladores_da_quality() {
        for name in [
            "Atualizar_PDV_Servicos26-06-7-5.exe",
            "Setup_PDV_Quality.exe",
            "SetupPDVServicos.exe",
            "QualitySetup 2026.exe",
        ] {
            assert!(is_installer(name), "{name}");
        }
        assert!(!is_installer("QualityPDV_PAF.exe"));
    }

    #[test]
    fn o_certificado_do_posto_nao_sai_no_registro() {
        let mut w = watcher("certificado");
        let now = Instant::now();
        w.look(now);
        w.delivered(orders(Some("pumps")));
        let code = "MIIKabc+/9".repeat(8);
        write(
            &w,
            LOG,
            format!("2026-12-30 18:00:00.000 Retorno {code}\r\n{code}\r\n{code}\r\nxYz12A==\r\n',fim\r\n").as_bytes(),
        );
        let lines = w.look(now).unwrap().lines;
        assert_eq!(
            lines[1..],
            [
                "2026-12-30 18:00:00.000 Retorno [código escondido]",
                "',fim"
            ]
        );
    }

    #[test]
    fn para_o_webposto_faz_e_liga_de_volta_so_o_que_estava_ligado() {
        let mut w = watcher("pausa");
        w.station.states = HashMap::from([
            ("pumps", State::Running),
            ("cloud", State::Stopped),
            ("fiscal", State::Stopping),
            ("pdv", State::Running),
            ("database", State::Running),
        ]);
        let done = w.paused(false, |_| Ok("Criada".to_owned()));
        assert_eq!(done.unwrap(), "Criada");
        let all = ["kill pumps", "kill fiscal", "start pumps", "start fiscal"];
        assert_eq!(w.station.calls, all);
        // Deu errado no banco: liga do mesmo jeito, e o erro é o do banco.
        w.station.calls.clear();
        let done = w.paused(false, |_| Err("Falhou.".to_owned()));
        assert_eq!(done.unwrap_err(), "Falhou.");
        assert_eq!(w.station.calls, all);
        w.station.updating = true;
        w.station.calls.clear();
        assert!(w.paused(false, |_| panic!("rodou")).is_err());
        assert!(w.station.calls.is_empty());
    }

    #[test]
    fn senha_errada_nao_para_o_posto() {
        let mut w = watcher("pausa-senha");
        w.station.databases = vec![Postgres {
            psql: PathBuf::from("/nao/existe/psql"),
            port: 5432,
            data: None,
        }];
        let script = Script {
            sql: "SELECT 1",
            user: "postgres",
            password: "x",
            database: "",
            rows: false,
        };
        assert!(w.run_sql(&script, true).is_err());
        assert!(w.station.calls.is_empty());
    }

    #[test]
    fn mostra_os_arquivos_dos_dois_bancos_e_rele_o_certo() {
        let mut w = watcher("arquivos");
        let root = w.station.root.clone();
        let mut databases = vec![];
        for (version, port) in [("13", 5432), ("9.5", 5433)] {
            let data = root.join(version).join("data");
            std::fs::create_dir_all(&data).unwrap();
            std::fs::write(data.join("pg_hba.conf"), "").unwrap();
            databases.push(Postgres {
                psql: root.join(version).join("bin").join("psql.exe"),
                port,
                data: Some(data),
            });
        }
        std::fs::create_dir_all(root.join("Conf")).unwrap();
        std::fs::write(root.join("Conf").join("PDV.ini"), "").unwrap();
        std::fs::write(root.join("Conf").join("logo.png"), "").unwrap();
        w.station.databases = databases;
        let found = w.shortcuts();
        let titles: Vec<_> = found.groups.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Banco 13, porta 5432", "Banco 9.5, porta 5433", "webPosto"]
        );
        assert_eq!(found.groups[2].paths.len(), 1);
        let file = found.groups[1].paths[0].clone();
        w.reload_database(&file).unwrap();
        assert_eq!(w.station.calls, ["reload 5433"]);
        assert!(w.reload_database(&found.groups[2].paths[0]).is_err());
    }

    #[test]
    fn a_versao_do_pdv_aparece_ate_com_ele_fechado() {
        let mut w = watcher("versao-fechado");
        let root = w.station.root.clone();
        std::fs::create_dir_all(root.join("Conf")).unwrap();
        std::fs::create_dir_all(root.join("PDV")).unwrap();
        std::fs::write(
            root.join("Conf").join("PDV.ini"),
            "PDV=1\r\n[BANCO DE DADOS]\r\nIP=localhost\r\n",
        )
        .unwrap();
        let program = root.join("PDV").join("QualityPDV_PAF.exe");
        std::fs::write(&program, "26.12.2.0").unwrap();
        w.station.states.remove("pdv");
        let now = Instant::now();
        let version = |w: &mut Watcher<Fake>| w.look(now).unwrap().pdv.unwrap().version;
        assert_eq!(version(&mut w).as_deref(), Some("26.12.2.0"));
        version(&mut w);
        assert_eq!(w.station.read.get(), 1, "não abre de novo sem mudar");
        // Atualizou: o arquivo é outro.
        std::fs::write(&program, "26.12.3.0").unwrap();
        let later = SystemTime::now() + Duration::from_secs(60);
        let file = std::fs::File::options().write(true).open(&program).unwrap();
        file.set_modified(later).unwrap();
        assert_eq!(version(&mut w).as_deref(), Some("26.12.3.0"));
    }

    #[test]
    fn o_pdv_e_o_banco_ninguem_reinicia_e_computador_comum_nao_tem_vigia() {
        let mut w = watcher("fora");
        for key in ["pdv", "database", "qualquer.exe"] {
            assert!(w.restart(key).is_err());
        }
        w.station.root = PathBuf::from("/nao/existe");
        assert!(w.look(Instant::now()).is_none());
    }

    #[test]
    fn a_porta_do_pay_sai_da_configuracao_e_mais_nada() {
        assert_eq!(server_port("#server.port=1\r\nserver.port=8090\r\n"), 8090);
        assert_eq!(server_port("server.port : 9000"), 9000);
        assert_eq!(server_port("server.port.x=1\nserver.port=abc\n"), 8080);
        assert_eq!(server_port(""), 8080);

        let mut w = watcher("porta");
        assert_eq!(w.look(Instant::now()).unwrap().pay_port, None);
        w.station.states.insert("pay", State::Running);
        // O serviço existe e a configuração não abriu: não inventa.
        assert_eq!(w.look(Instant::now()).unwrap().pay_port, None);
        let file = join(&w.station.root, PAY_CONFIG);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "senha=segredo\nserver.port=8090\n").unwrap();
        let report = serde_json::to_string(&w.look(Instant::now()).unwrap()).unwrap();
        assert!(report.contains(r#""payPort":8090"#));
        assert!(!report.contains("segredo"));
    }

    #[test]
    fn o_pay_que_nao_conecta_um_passo_por_vez() {
        use crate::pay::Owner;
        let held = |owner| Listener {
            pid: 77,
            program: "tomcat.exe".into(),
            owner,
        };
        let mut w = watcher("pay");
        assert!(w.check_pay("service", false).is_err());
        w.station.states.insert("pay", State::Stopped);
        assert_eq!(w.check_pay("service", false).unwrap_err(), "Está parado");
        assert!(w.check_pay("service", true).is_ok());
        assert_eq!(w.station.calls, ["start pay"]);

        // Outro programa na porta: diz quem é, e não fecha nada.
        w.station.calls.clear();
        w.station.listeners = vec![held(Owner::Other)];
        assert!(w
            .check_pay("port", true)
            .unwrap_err()
            .contains("tomcat.exe"));
        assert!(w.station.calls.is_empty());
        // O Pay antigo que ficou preso: esse se encerra, e o novo assume.
        w.station.listeners = vec![held(Owner::Pay), held(Owner::Leftover)];
        assert!(w.check_pay("port", true).is_ok());
        assert_eq!(w.station.calls, ["end 77", "kill pay", "start pay"]);

        assert!(w.check_pay("firewall", false).is_err());
        assert!(w.check_pay("firewall", true).unwrap().contains("8080"));
        assert!(w.check_pay("firewall", false).is_ok());
        assert_eq!(w.check_pay("antivirus", false).unwrap(), "Nada barrado");
        assert!(w.check_pay("do-futuro", false).is_err());
    }

    #[test]
    fn pergunta_a_versao_ao_pay_e_nao_fica_perguntando() {
        let mut w = watcher("versao-pay");
        w.station.states.insert("pay", State::Running);
        let now = Instant::now();
        let version = |w: &mut Watcher<Fake>, now| {
            let parts = w.look(now).unwrap().parts;
            parts.into_iter().find(|p| p.key == "pay").unwrap().version
        };
        assert_eq!(version(&mut w, now), None);
        w.station.page = Some(
            "HTTP/1.1 200 \r\nDate: 1.2.3\r\n\r\n<h1>webPostoPay 26.10.7</h1> porta 8080".into(),
        );
        assert_eq!(version(&mut w, now + ASK_SOON).as_deref(), Some("26.10.7"));
        let asked = w.station.read.get();
        version(&mut w, now + ASK_SOON * 2);
        assert_eq!(w.station.read.get(), asked);
        // Parou de responder por um momento: a última vale.
        w.station.page = None;
        let later = now + ASK_SOON + ASK_AGAIN;
        assert_eq!(version(&mut w, later).as_deref(), Some("26.10.7"));
        assert_eq!(
            version_in(r#"{"versao":"26.10.1","data":"01.01.2027"}"#).as_deref(),
            Some("26.10.1")
        );
    }

    #[test]
    fn le_a_resposta_que_o_pay_da_num_posto() {
        // Vista num posto em 01/01/2027. Para navegador ele responde XML.
        let xml = "HTTP/1.1 200 \r\n\r\n<BuildProperties><name>webPostoPayServer</name><time>2026-11-10T13:23:34.256Z</time><version>26.8.3</version><artifact>webPostoPayServer</artifact><group>com.quality</group></BuildProperties>";
        let json = r#"{"name":"webPostoPayServer","time":"2026-11-10T13:23:34.256Z","version":"26.8.3","group":"com.quality"}"#;
        let seconds = r#"{"time":1794317014.256000000,"version":"26.8.3"}"#;
        for answer in [xml, json, seconds] {
            assert_eq!(version_in(answer).as_deref(), Some("26.8.3"), "{answer}");
        }
    }

    #[test]
    fn cada_programa_diz_a_versao_do_seu_jeito() {
        let told = |part: &str, line: &str| told_version(part, &fold(line));
        assert_eq!(
            told("fiscal", "x ServicoVerificaAtualizacao - Versao Atual: 26.06.6.4 -> Versao para atualizacao: 26.06.7.5").as_deref(),
            Some("26.06.6.4")
        );
        assert_eq!(
            told("cloud", "x VerificarAtualizacao - Versao: 26.06.6.4").as_deref(),
            Some("26.06.6.4")
        );
        assert_eq!(
            told("pdv", "UPDATE nfce SET nfc_ds_xml = '<?xml?><procEmi>0</procEmi><verProc>26.06.7.5</verProc>").as_deref(),
            Some("26.06.7.5")
        );
        assert_eq!(told("pdv", "Versao Layout: 4.00"), None);
        // O que os arquivos dos programas trazem num posto de verdade, e que não é a versão.
        for wrong in [
            "1.0.0.0",
            "19.5.1.0",
            "2.12.0.0",
            "",
            "26",
            "26.13.1",
            "SVRS26.01.1",
        ] {
            assert_eq!(quality_version(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn mostra_a_versao_do_servico() {
        let mut w = watcher("versao");
        let now = Instant::now();
        w.look(now);
        write(
            &w,
            LOG,
            b"2026-12-30 18:00:32.037 Versao Servico:26.06.5.1\r\n",
        );
        assert_eq!(
            w.look(now).unwrap().parts[0].version.as_deref(),
            Some("26.06.5.1")
        );
    }
}
