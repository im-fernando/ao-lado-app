//! Os consertos simples de um computador novo: não dormir, não desligar o USB, a rede do posto como
//! particular, e o fuso com a hora automática. Quem manda escolhe só o nome do conserto. Cada um lê,
//! guarda o que havia, muda, e lê de novo: só diz que mudou quando viu mudado.

use crate::{
    clock::TOLERATED,
    device::{replace, Readers},
    prepare::{Net, NETS, TIME},
    printer::hidden,
    zone::Known,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Order {
    pub fix: String,
    /// Volta ao que era antes do nosso conserto.
    pub undo: bool,
    /// O apelido de um fuso do Brasil, de `ZONES`.
    pub zone: String,
    /// O roteador que a pessoa viu quando disse que a rede é a do posto.
    pub router: String,
    /// Alguém combinou com o posto: a hora das vendas muda junto com o fuso.
    pub sure: bool,
}

/// O apelido, o nome no Windows e os minutos em relação a Greenwich. Nenhum tem horário de verão:
/// os que já tiveram voltam a adiantar sozinhos num Windows sem atualização.
const ZONES: [(&str, &str, i32); 4] = [
    ("noronha", "UTC-02", -120),
    ("brasilia", "SA Eastern Standard Time", -180),
    ("manaus", "SA Western Standard Time", -240),
    ("acre", "SA Pacific Standard Time", -300),
];

const SLEEP: &str = "238c9fa8-0aad-41ed-83f4-97be242c8f20";
const STANDBY: &str = "29f6c1db-86da-48c5-9fdb-f2b67b1f44da";
const HIBERNATE: &str = "9d7815a6-7ee4-497e-8888-515a05f02364";
const USB: &str = "2a737441-1930-4402-8d77-b2bebba308a3";
const USB_NAP: &str = "48e6b7a6-50f5-4782-a5d4-53bb8f07e226";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Setting {
    Standby,
    Hibernate,
    Usb,
}

impl Setting {
    fn ids(self) -> (&'static str, &'static str) {
        match self {
            Setting::Standby => (SLEEP, STANDBY),
            Setting::Hibernate => (SLEEP, HIBERNATE),
            Setting::Usb => (USB, USB_NAP),
        }
    }
}

/// Um valor de um plano de energia. Zero é nunca dormir, ou nunca desligar o USB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Power {
    pub plan: String,
    pub setting: Setting,
    /// Vale fora da tomada.
    pub battery: bool,
    pub value: u32,
}

impl Power {
    fn is_same(&self, other: &Power) -> bool {
        (&self.plan, self.setting, self.battery) == (&other.plan, other.setting, other.battery)
    }
}

/// O que a empresa manda nos computadores dela: aí não se insiste.
#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Policies {
    pub sleep: bool,
    pub usb: bool,
    pub network: bool,
    pub clock: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct State {
    /// O plano em uso.
    pub active: String,
    pub power: Vec<Power>,
    pub zone: String,
    pub offset: Option<i32>,
    /// `NTP`, `NT5DS`, `AllSync` ou `NoSync`.
    pub time_source: String,
    /// A quem perguntar a hora.
    pub time_server: String,
    /// Como o serviço de hora começa. Quatro é desativado.
    pub time_start: Option<u32>,
    pub time_runs: bool,
    /// O computador é de um domínio, e a hora vem de lá.
    pub domain: bool,
    pub nets: Vec<Net>,
    /// Há webPosto aqui.
    pub folder: bool,
    pub policies: Policies,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Power(Vec<Power>),
    Zone(String),
    /// Os dois de uma vez, para a hora da parede não passar pela errada no meio. Se a hora não
    /// mudar, o fuso volta.
    ZoneAndClock {
        zone: String,
        from: String,
        milliseconds: i64,
    },
    Time {
        source: Option<String>,
        /// `Some(false)`: desativa o serviço.
        enabled: Option<bool>,
        run: bool,
    },
    Network {
        index: u32,
        private: bool,
    },
}

/// O Windows por baixo.
pub trait Fixer: Send {
    fn state(&mut self) -> Option<State>;
    /// O que deixaria de ser aceito se a rede passasse a particular.
    fn cut_by_private(&mut self) -> Option<Vec<String>>;
    /// Só pede. Quem diz se mudou é a leitura seguinte.
    fn act(&mut self, act: &Act);
    fn breath(&self) -> Duration {
        Duration::from_secs(1)
    }
}

/// O que dá para desfazer, e como era.
#[derive(Debug, PartialEq, Serialize)]
pub struct Undo {
    pub fix: &'static str,
    pub before: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Move {
    from: String,
    to: String,
}

/// O que havia antes de cada conserto. Fica no computador do posto.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    power: Vec<Power>,
    zone: Option<Move>,
    /// Os minutos do fuso de antes, para contar à pessoa.
    zone_was: i32,
    source: Option<Move>,
    /// O serviço de hora estava desativado.
    time_disabled: bool,
    /// O serviço de hora estava parado.
    time_stopped: bool,
    /// O fuso que a pessoa disse ser o do posto.
    chosen: Option<i32>,
    /// Alguém voltou o fuso depois de nós, ou o trocou: não se mexe mais sozinho.
    left: bool,
    /// Pedimos o fuso de `zone`, e não se viu se mudou: diferente dele não é prova de que foi alguém.
    unseen: bool,
    /// O mesmo de `left`, com a hora automática.
    time_left: bool,
    /// Os roteadores cuja rede passou de pública a particular.
    networks: BTreeMap<String, String>,
}

impl Memory {
    /// Arquivo estragado não se troca por um vazio: levaria junto o que havia antes.
    fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| LOST.to_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(_) => Err(LOST.to_owned()),
        }
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        serde_json::to_vec(self)
            .map_err(std::io::Error::from)
            .and_then(|bytes| replace(path, &bytes, Readers::Administrators))
            .map_err(|_| LOST.to_owned())
    }

    fn has_time(&self) -> bool {
        self.source.is_some() || self.time_disabled || self.time_stopped
    }
}

const SILENT: &str = "O Windows deste computador não respondeu. Tente de novo.";
const LOST: &str = "Não deu para guardar como estava antes, então não mudei nada.";
const POLICY: &str = "Não mudei: uma política da empresa decide isto neste computador.";
const OLD: &str = "O Ao Lado deste computador é antigo e não sabe fazer isto.";
const NOTHING: &str = "Não há o que desfazer: alguém já mudou isto depois.";
const SELLING: &str =
    "Este computador tem webPosto: combine com o posto antes, porque a hora das vendas muda.";
const OTHER_ROUTER: &str = "Não mudei: o roteador não é mais o mesmo. Olhe de novo.";

pub struct Bench {
    fixer: Box<dyn Fixer>,
    memory: PathBuf,
    /// Quanto a hora daqui está adiantada, na última conversa com a API.
    ahead: i64,
}

impl Bench {
    pub fn new(fixer: Box<dyn Fixer>, memory: PathBuf) -> Self {
        Self {
            fixer,
            memory,
            ahead: 0,
        }
    }

    /// Quem mudar o fuso à mão acerta a hora junto.
    pub fn measured(&mut self, ahead: i64) {
        self.ahead = ahead;
    }

    pub fn known(&self) -> Known {
        let memory = Memory::load(&self.memory).unwrap_or_default();
        Known {
            chosen: memory.chosen,
            left: memory.left,
        }
    }

    /// Acerta o fuso, e a hora com ele, sem ninguém pedir. `false`: já estava certo, ou alguém o
    /// trocou depois de nós e a escolha é dessa pessoa.
    pub fn keep_zone(&mut self, offset: i32) -> Result<bool, String> {
        let mut memory = Memory::load(&self.memory)?;
        let state = self.fixer.state().ok_or(SILENT)?;
        let was = state.offset.ok_or(SILENT)?;
        let (_, id, _) = ZONES.iter().find(|z| z.2 == offset).ok_or(OLD)?;
        if was == offset {
            return Ok(false);
        }
        let changed = memory.zone.as_ref().is_some_and(|z| z.to != state.zone);
        if changed && !memory.unseen {
            memory.left = true;
            memory.chosen = None;
            memory.save(&self.memory)?;
            return Ok(false);
        }
        let before = memory.clone();
        memory.zone = Some(Move {
            from: state.zone.clone(),
            to: (*id).to_owned(),
        });
        memory.zone_was = was;
        memory.unseen = true;
        memory.save(&self.memory)?;
        self.move_zone(id, &state);
        match self.until(|s| s.offset == Some(offset)) {
            Ok(()) => {
                memory.unseen = false;
                memory.save(&self.memory)?;
                Ok(true)
            }
            Err(None) => Err(unseen()),
            Err(Some(_)) => {
                before.save(&self.memory)?;
                Err("O Windows não aceitou o fuso.".to_owned())
            }
        }
    }

    /// Liga de novo a hora automática. `false`: alguém a desligou depois de nós, ou é a empresa que
    /// decide.
    pub fn keep_automatic(&mut self) -> Result<bool, String> {
        let mut memory = Memory::load(&self.memory)?;
        let state = self.fixer.state().ok_or(SILENT)?;
        if state.time_source.is_empty() {
            return Err(SILENT.to_owned());
        }
        if memory.time_left || state.policies.clock || is_automatic(&state) {
            return Ok(false);
        }
        if memory.has_time() {
            memory.time_left = true;
            memory.save(&self.memory)?;
            return Ok(false);
        }
        self.set_clock(&state, memory, &Order::default())?;
        Ok(true)
    }

    fn move_zone(&mut self, id: &str, state: &State) -> bool {
        let ahead = std::mem::take(&mut self.ahead);
        let both = ahead.abs() >= TOLERATED;
        self.fixer.act(&if both {
            Act::ZoneAndClock {
                zone: id.to_owned(),
                from: state.zone.clone(),
                milliseconds: -ahead,
            }
        } else {
            Act::Zone(id.to_owned())
        });
        both
    }

    /// Sem conserto nenhum feito, nem pergunta ao Windows.
    pub fn undoable(&mut self) -> Vec<Undo> {
        let memory = Memory::load(&self.memory).unwrap_or_default();
        if memory == Memory::default() {
            return vec![];
        }
        self.fixer
            .state()
            .map_or(vec![], |state| undoable(&state, &memory))
    }

    /// O fuso que alguém já disse ser o certo aqui.
    pub fn chosen_offset(&self) -> Option<i32> {
        Memory::load(&self.memory).ok()?.chosen
    }

    pub fn run(&mut self, order: &Order) -> Result<String, String> {
        let known = ["sleep", "usb", "network", "clock"];
        if !known.contains(&order.fix.as_str()) {
            return Err(OLD.to_owned());
        }
        let memory = Memory::load(&self.memory)?;
        let state = self.fixer.state().ok_or(SILENT)?;
        match (order.fix.as_str(), order.undo) {
            ("network", false) => self.make_private(&state, memory, &order.router),
            ("network", true) => self.make_public(&state, memory),
            ("clock", false) => self.set_clock(&state, memory, order),
            ("clock", true) => self.restore_clock(&state, memory, order.sure),
            (fix, false) => self.stay_awake(&state, memory, fix),
            (fix, true) => self.restore_power(&state, memory, fix),
        }
    }

    /// O Windows às vezes demora a contar o que acabou de mudar. `Err` traz o último estado visto.
    fn until(&mut self, done: impl Fn(&State) -> bool) -> Result<(), Option<Box<State>>> {
        let mut last = None;
        for turn in 0..3 {
            if turn > 0 {
                std::thread::sleep(self.fixer.breath());
            }
            match self.fixer.state() {
                Some(state) if done(&state) => return Ok(()),
                Some(state) => last = Some(Box::new(state)),
                None => {}
            }
        }
        Err(last)
    }

    fn stay_awake(
        &mut self,
        state: &State,
        mut memory: Memory,
        fix: &str,
    ) -> Result<String, String> {
        let before = told_power(state, &state.power, fix);
        let wrong: Vec<_> = state
            .power
            .iter()
            .filter(|p| belongs(p, fix) && p.value != 0)
            .cloned()
            .collect();
        if !state.power.iter().any(|p| belongs(p, fix)) {
            return Err("Não mudei: o Windows não disse como está a energia.".to_owned());
        }
        if wrong.is_empty() {
            return Ok("Já estava certo".to_owned());
        }
        if blocked(state, fix) {
            return Err(POLICY.to_owned());
        }
        memory
            .power
            .retain(|old| !wrong.iter().any(|p| p.is_same(old)));
        memory.power.extend(wrong.iter().cloned());
        memory.save(&self.memory)?;
        let zero = wrong
            .iter()
            .map(|p| Power {
                value: 0,
                ..p.clone()
            })
            .collect();
        self.fixer.act(&Act::Power(zero));
        let is_zero = |state: &State, p: &Power| value_of(state, p) == Some(0);
        match self.until(|state| wrong.iter().all(|p| is_zero(state, p))) {
            Ok(_) if fix == "sleep" => Ok(format!("Não dorme mais na tomada. Antes: {before}")),
            Ok(_) => Ok(format!("O USB fica sempre ligado. Antes: {before}")),
            Err(last) => {
                let Some(state) = last else {
                    return Err(unseen());
                };
                let left = wrong.iter().filter(|p| !is_zero(&state, p)).count();
                // O que não mudou não tem o que desfazer.
                memory
                    .power
                    .retain(|p| !belongs(p, fix) || is_zero(&state, p));
                memory.save(&self.memory)?;
                Err(if left == wrong.len() {
                    "O Windows não aceitou, e continua como estava.".to_owned()
                } else {
                    "Mudou só em parte: um dos planos de energia não aceitou.".to_owned()
                })
            }
        }
    }

    fn restore_power(
        &mut self,
        state: &State,
        mut memory: Memory,
        fix: &str,
    ) -> Result<String, String> {
        // Plano apagado, ou valor que alguém já trocou depois: não é mais nosso.
        let old: Vec<_> = memory
            .power
            .iter()
            .filter(|p| belongs(p, fix) && value_of(state, p) == Some(0))
            .cloned()
            .collect();
        if old.is_empty() {
            return Err(NOTHING.to_owned());
        }
        if blocked(state, fix) {
            return Err(POLICY.to_owned());
        }
        self.fixer.act(&Act::Power(old.clone()));
        self.until(|state| old.iter().all(|p| value_of(state, p) == Some(p.value)))
            .map_err(|_| unreturned())?;
        memory.power.retain(|p| !belongs(p, fix));
        memory.save(&self.memory)?;
        Ok("Voltou como era".to_owned())
    }

    fn make_private(
        &mut self,
        state: &State,
        mut memory: Memory,
        router: &str,
    ) -> Result<String, String> {
        if router.is_empty() {
            return Err("Não mudei: não deu para reconhecer o roteador desta rede.".to_owned());
        }
        let net = net_of(state, router).ok_or(OTHER_ROUTER)?;
        // Ligado direto na internet, sem roteador no meio, particular abriria o computador a todos.
        if !net
            .address
            .parse::<Ipv4Addr>()
            .map_or(false, |ip| ip.is_private())
        {
            return Err("Não mudei: esta rede não é de dentro do posto.".to_owned());
        }
        match net.profile.as_str() {
            "Private" => return Ok("Já estava como particular".to_owned()),
            "Public" => {}
            _ => return Err("Não mudei: quem cuida desta rede é o servidor da empresa.".to_owned()),
        }
        if state.policies.network {
            return Err(POLICY.to_owned());
        }
        // Liberação feita só para rede pública pararia de valer, e cortaria quem já usa.
        let cut = self.fixer.cut_by_private().ok_or(SILENT)?;
        if let Some(first) = cut.first() {
            let more = match cut.len() {
                1 => String::new(),
                n => format!(" e mais {}", n - 1),
            };
            return Err(format!(
                "Não mudei: o firewall trata diferente a rede particular, e isto poderia parar: {}{more}.",
                first.chars().take(80).collect::<String>()
            ));
        }
        memory
            .networks
            .insert(router.to_owned(), net.profile.clone());
        memory.save(&self.memory)?;
        self.fixer.act(&Act::Network {
            index: net.index,
            private: true,
        });
        match self.until(|state| is_profile(state, router, "Private")) {
            Ok(_) => Ok(format!(
                "A rede {} passou a particular. Antes: pública",
                net.name
            )),
            Err(None) => Err(unseen()),
            Err(Some(_)) => {
                memory.networks.remove(router);
                memory.save(&self.memory)?;
                Err("O Windows não aceitou, e a rede continua pública.".to_owned())
            }
        }
    }

    fn make_public(&mut self, state: &State, mut memory: Memory) -> Result<String, String> {
        let (router, net) = memory
            .networks
            .keys()
            .find_map(|router| Some((router.clone(), net_of(state, router)?)))
            .ok_or("Este computador não está mais na rede em que mudei.")?;
        if net.profile != "Private" {
            return Err(NOTHING.to_owned());
        }
        if state.policies.network {
            return Err(POLICY.to_owned());
        }
        self.fixer.act(&Act::Network {
            index: net.index,
            private: false,
        });
        self.until(|state| is_profile(state, &router, "Public"))
            .map_err(|_| unreturned())?;
        memory.networks.remove(&router);
        memory.save(&self.memory)?;
        Ok("A rede voltou a ser pública".to_owned())
    }

    fn set_clock(
        &mut self,
        state: &State,
        mut memory: Memory,
        order: &Order,
    ) -> Result<String, String> {
        let offset = state.offset.ok_or(SILENT)?;
        let zone = match order.zone.as_str() {
            "" => None,
            name => Some(ZONES.iter().find(|z| z.0 == name).ok_or(OLD)?),
        };
        // O nome pode ser outro, e a hora a mesma: aí não se mexe.
        let to = zone.filter(|z| z.2 != offset);
        if to.is_some() && state.folder && !order.sure {
            return Err(SELLING.to_owned());
        }
        let quiet = !is_automatic(state);
        if quiet && state.policies.clock {
            return Err(POLICY.to_owned());
        }
        if quiet && !state.domain && state.time_server.trim().is_empty() {
            return Err("Não mudei: o Windows não tem um servidor de hora configurado.".to_owned());
        }
        let was = memory.clone();
        if let Some(zone) = zone {
            memory.chosen = Some(zone.2);
            memory.left = false;
            memory.unseen = false;
            // O que alguém já trocou por fora não é mais nosso.
            memory.zone = memory.zone.filter(|z| z.to == state.zone);
        }
        memory.time_left = false;
        if let Some((_, id, _)) = to {
            memory.zone = Some(Move {
                from: state.zone.clone(),
                to: (*id).to_owned(),
            });
            memory.zone_was = offset;
        }
        let source = (state.time_source == "NoSync")
            .then(|| if state.domain { "NT5DS" } else { "NTP" }.to_owned());
        if quiet {
            memory.source = source.clone().map(|to| Move {
                from: state.time_source.clone(),
                to,
            });
            memory.time_disabled = state.time_start == Some(4);
            memory.time_stopped = !state.time_runs;
        }
        if memory != was {
            memory.save(&self.memory)?;
        }
        if to.is_none() && !quiet {
            return Ok("Já estava certo".to_owned());
        }
        let both = to.map_or(false, |z| self.move_zone(z.1, state));
        if quiet {
            self.fixer.act(&Act::Time {
                source,
                enabled: memory.time_disabled.then_some(true),
                run: true,
            });
        }
        let zone_right = |state: &State| to.map_or(true, |z| state.offset == Some(z.2));
        let last = match self.until(|s| zone_right(s) && (!quiet || is_automatic(s))) {
            Ok(_) => {
                let mut said = vec![];
                if let Some(zone) = to {
                    said.push(format!(
                        "O fuso passou a {}. Antes: {}",
                        offset_text(zone.2),
                        offset_text(offset)
                    ));
                }
                if both {
                    said.push("A hora foi acertada junto".to_owned());
                }
                if quiet {
                    said.push("A hora passou a se acertar pela internet".to_owned());
                }
                return Ok(said.join(". "));
            }
            Err(None) => {
                memory.unseen = true;
                memory.save(&self.memory)?;
                return Err(unseen());
            }
            Err(Some(last)) => last,
        };
        // Só fica anotado o que mudou de fato.
        let (zone_ok, time_ok) = (zone_right(&last), !quiet || is_automatic(&last));
        if !zone_ok {
            memory.zone = was.zone;
            memory.zone_was = was.zone_was;
            memory.chosen = was.chosen;
            memory.left = was.left;
        }
        if !time_ok && last.time_source == state.time_source && last.time_start == state.time_start
        {
            memory.source = was.source;
            memory.time_disabled = was.time_disabled;
            memory.time_stopped = was.time_stopped;
        }
        memory.save(&self.memory)?;
        Err(match (zone_ok, time_ok) {
            (true, false) if to.is_some() => {
                "O fuso mudou, e a hora automática o Windows não aceitou."
            }
            (false, true) if quiet => "A hora automática ligou, e o fuso o Windows não aceitou.",
            _ => "O Windows não aceitou, e continua como estava.",
        }
        .to_owned())
    }

    fn restore_clock(
        &mut self,
        state: &State,
        mut memory: Memory,
        sure: bool,
    ) -> Result<String, String> {
        let zone = memory.zone.clone().filter(|z| z.to == state.zone);
        let time = memory.has_time() && is_time_ours(state, &memory);
        if zone.is_none() && !time {
            return Err(NOTHING.to_owned());
        }
        if zone.is_some() && state.folder && !sure {
            return Err(SELLING.to_owned());
        }
        if time && state.policies.clock {
            return Err(POLICY.to_owned());
        }
        if let Some(zone) = &zone {
            self.fixer.act(&Act::Zone(zone.from.clone()));
        }
        let source = memory.source.clone().map(|s| s.from);
        let disabled = memory.time_disabled;
        if time {
            self.fixer.act(&Act::Time {
                source: source.clone(),
                enabled: disabled.then_some(false),
                run: !memory.time_stopped,
            });
        }
        let right = |state: &State| {
            zone.as_ref().map_or(true, |z| state.zone == z.from)
                && (!time
                    || (source.as_ref().map_or(true, |s| *s == state.time_source)
                        && (!disabled || state.time_start == Some(4))))
        };
        self.until(right).map_err(|_| unreturned())?;
        memory.left |= zone.is_some();
        memory.time_left |= time;
        memory.zone = None;
        memory.chosen = None;
        memory.source = None;
        memory.time_disabled = false;
        memory.time_stopped = false;
        memory.save(&self.memory)?;
        Ok("Voltou como era".to_owned())
    }
}

fn unseen() -> String {
    "Pedi a mudança, e o Windows não respondeu depois. Olhe de novo para ver como ficou.".to_owned()
}
fn unreturned() -> String {
    "O Windows não voltou tudo como era. Tente de novo.".to_owned()
}

/// Dormir só interessa na tomada. O USB, sempre.
fn belongs(power: &Power, fix: &str) -> bool {
    match power.setting {
        Setting::Usb => fix == "usb",
        Setting::Standby | Setting::Hibernate => fix == "sleep" && !power.battery,
    }
}

fn blocked(state: &State, fix: &str) -> bool {
    if fix == "usb" {
        state.policies.usb
    } else {
        state.policies.sleep
    }
}

fn value_of(state: &State, power: &Power) -> Option<u32> {
    state
        .power
        .iter()
        .find(|p| p.is_same(power))
        .map(|p| p.value)
}

fn net_of<'a>(state: &'a State, router: &str) -> Option<&'a Net> {
    state.nets.iter().find(|net| net.router_id() == router)
}

fn is_profile(state: &State, router: &str, profile: &str) -> bool {
    net_of(state, router).map_or(false, |net| net.profile == profile)
}

fn is_automatic(state: &State) -> bool {
    !state.time_source.is_empty() && state.time_source != "NoSync" && state.time_start != Some(4)
}

fn is_time_ours(state: &State, memory: &Memory) -> bool {
    is_automatic(state)
        && memory
            .source
            .as_ref()
            .map_or(true, |s| s.to == state.time_source)
}

fn offset_text(minutes: i32) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    let minutes = minutes.abs();
    format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Como era no plano em uso, que é o que a pessoa via.
fn told_power(state: &State, power: &[Power], fix: &str) -> String {
    let current: Vec<_> = power
        .iter()
        .filter(|p| belongs(p, fix) && p.value != 0 && p.plan == state.active)
        .collect();
    if current.is_empty() {
        return "só em outro plano de energia".to_owned();
    }
    if fix == "usb" {
        return "o Windows podia desligar".to_owned();
    }
    let first = current.iter().min_by_key(|p| p.value);
    first.map_or_else(String::new, |p| {
        let verb = if p.setting == Setting::Hibernate {
            "hibernava"
        } else {
            "dormia"
        };
        match p.value / 60 {
            0 => format!("{verb} em {} segundos", p.value),
            1 => format!("{verb} em 1 minuto"),
            n => format!("{verb} em {n} minutos"),
        }
    })
}

/// Só o que continua como nós deixamos.
fn undoable(state: &State, memory: &Memory) -> Vec<Undo> {
    let mut all = vec![];
    for fix in ["sleep", "usb"] {
        let ours: Vec<_> = memory
            .power
            .iter()
            .filter(|p| belongs(p, fix) && value_of(state, p) == Some(0))
            .cloned()
            .collect();
        if !ours.is_empty() {
            let before = told_power(state, &ours, fix);
            all.push(Undo { fix, before });
        }
    }
    if memory
        .networks
        .keys()
        .any(|router| is_profile(state, router, "Private"))
    {
        all.push(Undo {
            fix: "network",
            before: "pública".to_owned(),
        });
    }
    let zone = memory.zone.as_ref().filter(|z| z.to == state.zone);
    let time = memory.has_time() && is_time_ours(state, memory);
    if zone.is_some() || time {
        let mut before = vec![];
        if zone.is_some() {
            before.push(format!("fuso {}", offset_text(memory.zone_was)));
        }
        if time {
            before.push("hora sem acerto automático".to_owned());
        }
        all.push(Undo {
            fix: "clock",
            before: before.join(", "),
        });
    }
    all
}

const START: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8;";

/// O que `State` lê. Nada aqui grava.
pub fn state_script() -> String {
    STATE
        .replace("@NETS@", NETS)
        .replace("@TIME@", TIME)
        .replace('\n', "")
}

const STATE: &str = r"[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ErrorActionPreference='SilentlyContinue';
$id='[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}';
$ac=[regex]::Match((powercfg /getactivescheme|Out-String),$id).Value.ToLower();
$pl=@([regex]::Matches((powercfg /list|Out-String),$id)|%{$_.Value.ToLower()}|Sort-Object -Unique);
function Pair($plan,$group,$setting){foreach($q in '/qh','/q'){$h=@(powercfg $q $plan $group $setting|Select-String ':\s*0x([0-9a-fA-F]{8})\s*$'|%{[Convert]::ToUInt32($_.Matches[0].Groups[1].Value,16)});if($h.Count -ge 2){return $h[($h.Count-2)..($h.Count-1)]}}};
$kinds=@(@('standby','238c9fa8-0aad-41ed-83f4-97be242c8f20','29f6c1db-86da-48c5-9fdb-f2b67b1f44da'),@('hibernate','238c9fa8-0aad-41ed-83f4-97be242c8f20','9d7815a6-7ee4-497e-8888-515a05f02364'),@('usb','2a737441-1930-4402-8d77-b2bebba308a3','48e6b7a6-50f5-4782-a5d4-53bb8f07e226'));
$pw=@(foreach($p in $pl){foreach($k in $kinds){$v=@(Pair $p $k[1] $k[2]);if($v.Count -eq 2){[ordered]@{plan=$p;setting=$k[0];battery=$false;value=$v[0]};[ordered]@{plan=$p;setting=$k[0];battery=$true;value=$v[1]}}}});
@NETS@
@TIME@
$tz=[TimeZoneInfo]::Local;
$pk='HKLM:\SOFTWARE\Policies\Microsoft\';
function Ruled($setting){[bool](Test-Path -LiteralPath ($pk+'Power\PowerSettings\'+$setting))};
$pn=[bool]@(Get-ChildItem -LiteralPath ($pk+'Windows NT\CurrentVersion\NetworkList\Signatures')|%{Get-ItemProperty -LiteralPath $_.PSPath}|?{$null -ne $_.Category -or $_.CategoryReadOnly -eq 1}).Count;
$pt=[bool](Get-ItemProperty -LiteralPath ($pk+'W32Time\Parameters')).Type;
ConvertTo-Json -Depth 4 -Compress ([ordered]@{active=$ac;power=$pw;zone=[string]$tz.Id;offset=$(if($tz){[int]$tz.GetUtcOffset((Get-Date)).TotalMinutes}else{$null});time_source=[string]$tp.Type;time_server=[string]$tp.NtpServer;time_start=$(if($null -ne $ts){[int]$ts}else{$null});time_runs=([string](Get-Service -Name W32Time).Status -eq 'Running');domain=[bool](Get-CimInstance Win32_ComputerSystem).PartOfDomain;nets=$nt;folder=[bool](Test-Path -LiteralPath 'C:\Quality');policies=[ordered]@{sleep=((Ruled '29f6c1db-86da-48c5-9fdb-f2b67b1f44da') -or (Ruled '9d7815a6-7ee4-497e-8888-515a05f02364'));usb=(Ruled '48e6b7a6-50f5-4782-a5d4-53bb8f07e226');network=$pn;clock=$pt}});exit 0";

/// As regras do Windows vêm em pares, uma para cada tipo de rede, e têm grupo. As de programa, que
/// alguém liberou numa janela, não têm: são essas que se perderiam. Só lê.
pub fn firewall_script() -> String {
    FIREWALL.replace('\n', "")
}

const FIREWALL: &str = r"[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ErrorActionPreference='Stop';
try{$out=@();
$pf=@{};Get-NetFirewallProfile -PolicyStore ActiveStore|%{$pf[[string]$_.Name]=$_};
$a=$pf['Public'];$b=$pf['Private'];if(-not $a -or -not $b){exit 1};
if([string]$b.Enabled -ne 'False' -and [string]$a.Enabled -eq 'False'){$out+='o firewall, desligado só na pública'};
if([string]$b.Enabled -ne 'False'){
if([string]$b.DefaultInboundAction -ne [string]$a.DefaultInboundAction -or [string]$b.DefaultOutboundAction -ne [string]$a.DefaultOutboundAction -or [string]$b.AllowInboundRules -ne [string]$a.AllowInboundRules -or [string]$b.AllowLocalFirewallRules -ne [string]$a.AllowLocalFirewallRules){$out+='as regras gerais do firewall'};
foreach($r in @(Get-NetFirewallRule -PolicyStore ActiveStore)){if([string]$r.Enabled -ne 'True' -or $r.Group){continue};$w=@(([string]$r.Profile) -split ',\s*');if($w -contains 'Any'){continue};$pu=$w -contains 'Public';$pr=$w -contains 'Private';if(([string]$r.Action -eq 'Allow' -and $pu -and -not $pr) -or ([string]$r.Action -eq 'Block' -and $pr -and -not $pu)){$out+=[string]$r.DisplayName}}};
ConvertTo-Json -Compress @($out|Select-Object -Unique)}catch{exit 1};exit 0";

/// `None`: saiu algo que não é um plano de energia do Windows.
fn plan_id(text: &str) -> Option<&str> {
    let sizes: Vec<_> = text.split('-').map(str::len).collect();
    let hex = text.chars().all(|c| c == '-' || c.is_ascii_hexdigit());
    (hex && sizes == [8, 4, 4, 4, 12]).then_some(text)
}

/// O Windows 8 não tem `Set-TimeZone`, e é nele que o horário de verão ficou.
const SET_ZONE: &str = "function Zone($id){if(Get-Command Set-TimeZone -ErrorAction SilentlyContinue){Set-TimeZone -Id $id}else{tzutil.exe /s $id;if($LASTEXITCODE){throw 'fuso'}}};";

pub fn act_script(act: &Act) -> String {
    let body = match act {
        Act::Power(all) => {
            let lines: String = all
                .iter()
                .filter_map(|p| {
                    let (group, setting) = p.setting.ids();
                    let side = if p.battery { "dc" } else { "ac" };
                    Some(format!(
                        "powercfg /set{side}valueindex {} {group} {setting} {};",
                        plan_id(&p.plan)?,
                        p.value
                    ))
                })
                .collect();
            // O plano em uso só relê os valores quando é escolhido de novo. É o mesmo de antes.
            format!("{lines}$a=[regex]::Match((powercfg /getactivescheme|Out-String),'[0-9a-fA-F]{{8}}(?:-[0-9a-fA-F]{{4}}){{3}}-[0-9a-fA-F]{{12}}').Value;if($a){{powercfg /setactive $a}};")
        }
        Act::Zone(id) => format!("{SET_ZONE}Zone {};", hidden(id)),
        // O PowerShell guarda o fuso em que abriu, e contaria a hora por ele.
        Act::ZoneAndClock {
            zone,
            from,
            milliseconds,
        } => format!(
            "{SET_ZONE}$ErrorActionPreference='Stop';Zone {};[TimeZoneInfo]::ClearCachedData();try{{Set-Date -Adjust ([TimeSpan]::FromMilliseconds({milliseconds}))|Out-Null}}catch{{Zone {}}};",
            hidden(zone),
            hidden(from)
        ),
        Act::Time {
            source,
            enabled,
            run,
        } => {
            let mut text = String::new();
            if let Some(source) = source {
                text += &format!(
                    "Set-ItemProperty -LiteralPath 'HKLM:\\SYSTEM\\CurrentControlSet\\Services\\W32Time\\Parameters' -Name Type -Value {};",
                    hidden(source)
                );
            }
            if *enabled == Some(true) {
                text += "sc.exe config w32time start= demand;";
            }
            // Não pede acerto agora: o relógio anda aos poucos, sem pulo no meio de uma venda.
            text += if *run {
                "Start-Service -Name W32Time;w32tm.exe /config /update;"
            } else {
                "Stop-Service -Name W32Time;"
            };
            if *enabled == Some(false) {
                text += "sc.exe config w32time start= disabled;";
            }
            text
        }
        Act::Network { index, private } => format!(
            "Set-NetConnectionProfile -InterfaceIndex {index} -NetworkCategory {};",
            if *private { "Private" } else { "Public" }
        ),
    };
    format!("{START}$ErrorActionPreference='Continue';{body}exit 0")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
    const HIGH: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
    const MAC: &str = "A4-2B-B0-11-22-33";

    /// Um Windows de mentira: muda o que mandam, menos o que recusa.
    #[derive(Default)]
    struct Pc {
        state: State,
        cut: Vec<String>,
        acts: Vec<Act>,
        /// O plano que não aceita mudança.
        stuck: Option<&'static str>,
        refuses: bool,
        silent: bool,
    }
    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Pc>>);
    // SAFETY: cada teste usa o seu numa linha só.
    unsafe impl Send for Fake {}

    impl Fixer for Fake {
        fn state(&mut self) -> Option<State> {
            let pc = self.0.borrow();
            (!pc.silent).then(|| pc.state.clone())
        }
        fn cut_by_private(&mut self) -> Option<Vec<String>> {
            Some(self.0.borrow().cut.clone())
        }
        fn act(&mut self, act: &Act) {
            let pc = &mut *self.0.borrow_mut();
            pc.acts.push(act.clone());
            if pc.refuses {
                return;
            }
            match act {
                Act::Power(all) => {
                    for new in all.iter().filter(|p| Some(p.plan.as_str()) != pc.stuck) {
                        for old in pc.state.power.iter_mut().filter(|p| p.is_same(new)) {
                            old.value = new.value;
                        }
                    }
                }
                Act::Zone(id) | Act::ZoneAndClock { zone: id, .. } => {
                    pc.state.zone = id.clone();
                    pc.state.offset = ZONES.iter().find(|z| z.1 == id).map(|z| z.2);
                }
                Act::Time {
                    source,
                    enabled,
                    run,
                } => {
                    if let Some(source) = source {
                        pc.state.time_source = source.clone();
                    }
                    if let Some(enabled) = enabled {
                        pc.state.time_start = Some(if *enabled { 3 } else { 4 });
                    }
                    pc.state.time_runs = *run;
                }
                Act::Network { index, private } => {
                    for net in pc.state.nets.iter_mut().filter(|n| n.index == *index) {
                        net.profile = if *private { "Private" } else { "Public" }.into();
                    }
                }
            }
        }
        fn breath(&self) -> Duration {
            Duration::ZERO
        }
    }

    fn power(plan: &str, setting: Setting, battery: bool, value: u32) -> Power {
        Power {
            plan: plan.into(),
            setting,
            battery,
            value,
        }
    }
    fn fresh() -> State {
        use Setting::{Hibernate, Standby, Usb};
        State {
            active: BALANCED.into(),
            power: vec![
                power(BALANCED, Standby, false, 1800),
                power(BALANCED, Standby, true, 900),
                power(BALANCED, Hibernate, false, 0),
                power(BALANCED, Hibernate, true, 10800),
                power(BALANCED, Usb, false, 1),
                power(BALANCED, Usb, true, 1),
                power(HIGH, Standby, false, 0),
                power(HIGH, Standby, true, 0),
                power(HIGH, Hibernate, false, 7200),
                power(HIGH, Hibernate, true, 7200),
                power(HIGH, Usb, false, 0),
                power(HIGH, Usb, true, 1),
            ],
            zone: "Pacific Standard Time".into(),
            offset: Some(-480),
            time_source: "NoSync".into(),
            time_server: "time.windows.com,0x9".into(),
            time_start: Some(4),
            nets: vec![Net {
                name: "Ethernet".into(),
                address: "192.168.1.40".into(),
                profile: "Public".into(),
                index: 7,
                gateway: "192.168.1.1".into(),
                mac: MAC.into(),
                ..Net::default()
            }],
            ..State::default()
        }
    }
    fn bench(name: &str, state: State) -> (Bench, Fake) {
        let dir = std::env::temp_dir().join(format!("ao-lado-r-{}-{name}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let fake = Fake::default();
        fake.0.borrow_mut().state = state;
        let bench = Bench::new(Box::new(fake.clone()), dir.join("consertos.json"));
        (bench, fake)
    }
    fn order(fix: &str) -> Order {
        Order {
            fix: fix.into(),
            ..Order::default()
        }
    }
    fn undo(fix: &str) -> Order {
        Order {
            undo: true,
            sure: true,
            ..order(fix)
        }
    }
    fn router() -> String {
        fresh().nets[0].router_id()
    }

    #[test]
    fn nao_dorme_em_plano_nenhum_e_volta_exatamente_ao_que_era() {
        let (mut bench, pc) = bench("dormir", fresh());
        let said = bench.run(&order("sleep")).unwrap();
        assert!(said.contains("Antes: dormia em 30 minutos"), "{said}");
        let now = pc.0.borrow().state.clone();
        assert!(now
            .power
            .iter()
            .filter(|p| belongs(p, "sleep"))
            .all(|p| p.value == 0));
        // Na bateria e no USB, nada mudou.
        for (old, new) in fresh().power.iter().zip(&now.power) {
            assert!(belongs(old, "sleep") || old == new);
        }
        // De novo: não muda nada, e não esquece o que havia.
        assert_eq!(bench.run(&order("sleep")).unwrap(), "Já estava certo");
        assert_eq!(pc.0.borrow().acts.len(), 1);
        assert_eq!(bench.undoable()[0].before, "dormia em 30 minutos");
        bench.run(&undo("sleep")).unwrap();
        assert_eq!(pc.0.borrow().state, fresh());
        assert!(bench.undoable().is_empty());
        assert!(bench.run(&undo("sleep")).is_err());
    }

    #[test]
    fn o_usb_fica_ligado_na_tomada_e_na_bateria() {
        let (mut bench, pc) = bench("usb", fresh());
        bench.run(&order("usb")).unwrap();
        bench.run(&order("sleep")).unwrap();
        let usb = |pc: &Fake| -> Vec<u32> {
            let state = pc.0.borrow().state.clone();
            let all = state.power.iter().filter(|p| belongs(p, "usb"));
            all.map(|p| p.value).collect()
        };
        assert_eq!(usb(&pc), [0; 4]);
        bench.run(&undo("usb")).unwrap();
        assert_eq!(usb(&pc), [1, 1, 0, 1]);
        // Um não desfaz o outro.
        assert_eq!(bench.undoable().len(), 1);
    }

    #[test]
    fn o_que_alguem_mudou_depois_nao_e_desfeito() {
        let (mut bench, pc) = bench("depois", fresh());
        bench.run(&order("sleep")).unwrap();
        pc.0.borrow_mut().state.power[0].value = 2700;
        bench.run(&undo("sleep")).unwrap();
        let values: Vec<_> = pc.0.borrow().state.power.iter().map(|p| p.value).collect();
        assert_eq!((values[0], values[8]), (2700, 7200));
        // E consertar de novo guarda o valor novo, e não o da primeira vez.
        bench.run(&order("sleep")).unwrap();
        bench.run(&undo("sleep")).unwrap();
        assert_eq!(pc.0.borrow().state.power[0].value, 2700);
    }

    #[test]
    fn nao_mudou_e_dito_e_politica_nao_se_insiste() {
        let (mut bench, pc) = bench("recusa", fresh());
        pc.0.borrow_mut().refuses = true;
        for fix in ["sleep", "usb", "clock", "network"] {
            let mut order = order(fix);
            order.router = router();
            order.zone = "brasilia".into();
            let said = bench.run(&order).unwrap_err();
            assert!(said.contains("não aceitou"), "{fix}: {said}");
        }
        assert_eq!(pc.0.borrow().state, fresh());
        assert!(bench.undoable().is_empty());
        assert_eq!(bench.chosen_offset(), None);

        pc.0.borrow_mut().acts.clear();
        pc.0.borrow_mut().refuses = false;
        pc.0.borrow_mut().state.policies = Policies {
            sleep: true,
            usb: true,
            network: true,
            clock: true,
        };
        for fix in ["sleep", "usb", "clock", "network"] {
            let mut order = order(fix);
            order.router = router();
            assert_eq!(bench.run(&order).unwrap_err(), POLICY);
        }
        assert!(pc.0.borrow().acts.is_empty());
    }

    #[test]
    fn um_plano_que_recusa_nao_vira_certo_nem_perde_os_outros() {
        let (mut bench, pc) = bench("parte", fresh());
        pc.0.borrow_mut().stuck = Some(HIGH);
        let said = bench.run(&order("sleep")).unwrap_err();
        assert!(said.contains("em parte"), "{said}");
        bench.run(&undo("sleep")).unwrap();
        assert_eq!(pc.0.borrow().state, fresh());
    }

    #[test]
    fn sem_conseguir_guardar_nao_muda_nada() {
        let (mut bench, pc) = bench("guardar", fresh());
        std::fs::create_dir_all(bench.memory.parent().unwrap()).unwrap();
        std::fs::write(&bench.memory, b"{estragado").unwrap();
        for fix in ["sleep", "usb", "clock"] {
            assert_eq!(bench.run(&order(fix)).unwrap_err(), LOST);
        }
        assert!(pc.0.borrow().acts.is_empty());
    }

    #[test]
    fn so_a_rede_do_roteador_que_a_pessoa_viu_passa_a_particular() {
        let (mut bench, pc) = bench("rede", fresh());
        let with = |router: &str| Order {
            router: router.into(),
            ..order("network")
        };
        assert!(bench.run(&with("")).is_err());
        assert_eq!(bench.run(&with("outro")).unwrap_err(), OTHER_ROUTER);
        // O notebook foi para outro lugar, com o mesmo endereço.
        pc.0.borrow_mut().state.nets[0].mac = "A4-2B-B0-99-99-99".into();
        assert_eq!(bench.run(&with(&router())).unwrap_err(), OTHER_ROUTER);
        pc.0.borrow_mut().state.nets[0].mac = MAC.into();
        pc.0.borrow_mut().state.nets[0].address = "177.10.20.30".into();
        assert!(bench.run(&with(&router())).is_err());
        pc.0.borrow_mut().state.nets[0].address = "192.168.1.40".into();
        assert!(pc.0.borrow().acts.is_empty());

        bench.run(&with(&router())).unwrap();
        assert_eq!(pc.0.borrow().state.nets[0].profile, "Private");
        bench.run(&with(&router())).unwrap();
        assert_eq!(pc.0.borrow().acts.len(), 1);
        assert_eq!(bench.undoable()[0].fix, "network");
        // Em outra rede não há o que voltar.
        pc.0.borrow_mut().state.nets[0].mac = "A4-2B-B0-99-99-99".into();
        assert!(bench.undoable().is_empty());
        assert!(bench.run(&undo("network")).is_err());
        pc.0.borrow_mut().state.nets[0].mac = MAC.into();
        bench.run(&undo("network")).unwrap();
        assert_eq!(pc.0.borrow().state, fresh());
    }

    #[test]
    fn liberacao_que_so_vale_na_publica_segura_a_mudanca() {
        let (mut bench, pc) = bench("firewall", fresh());
        pc.0.borrow_mut().cut = vec!["PostgreSQL".into(), "PDV".into()];
        let mut order = order("network");
        order.router = router();
        let said = bench.run(&order).unwrap_err();
        assert!(said.contains("PostgreSQL e mais 1"), "{said}");
        pc.0.borrow_mut().cut.clear();
        pc.0.borrow_mut().state.nets[0].profile = "DomainAuthenticated".into();
        assert!(bench.run(&order).is_err());
        assert!(pc.0.borrow().acts.is_empty());
    }

    #[test]
    fn acerta_o_fuso_e_a_hora_automatica_e_volta() {
        let (mut bench, pc) = bench("hora", fresh());
        let mut order = order("clock");
        order.zone = "brasilia".into();
        let said = bench.run(&order).unwrap();
        assert!(said.contains("-03:00. Antes: -08:00"), "{said}");
        {
            let state = &pc.0.borrow().state;
            assert_eq!(state.offset, Some(-180));
            assert_eq!(state.time_source, "NTP");
            assert_eq!((state.time_start, state.time_runs), (Some(3), true));
        }
        assert_eq!(bench.chosen_offset(), Some(-180));
        assert_eq!(bench.run(&order).unwrap(), "Já estava certo");
        let all = bench.undoable();
        assert_eq!(all[0].before, "fuso -08:00, hora sem acerto automático");
        pc.0.borrow_mut().state.offset = Some(-180);
        bench.run(&undo("clock")).unwrap();
        let mut now = pc.0.borrow().state.clone();
        now.offset = Some(-480);
        assert_eq!(now, fresh());
        assert_eq!(bench.chosen_offset(), None);
    }

    #[test]
    fn com_webposto_o_fuso_so_muda_com_alguem_de_acordo() {
        let mut state = fresh();
        state.folder = true;
        let (mut bench, pc) = bench("vendendo", state);
        let mut order = order("clock");
        order.zone = "brasilia".into();
        assert_eq!(bench.run(&order).unwrap_err(), SELLING);
        assert!(pc.0.borrow().acts.is_empty());
        // Só a hora automática não muda a hora de venda nenhuma.
        order.zone.clear();
        bench.run(&order).unwrap();
        order.zone = "brasilia".into();
        order.sure = true;
        bench.run(&order).unwrap();
        let back = Order {
            sure: false,
            ..undo("clock")
        };
        assert_eq!(bench.run(&back).unwrap_err(), SELLING);
        bench.run(&undo("clock")).unwrap();
        // As duas vezes contam como uma: volta ao começo das duas.
        assert_eq!(pc.0.borrow().state.time_source, "NoSync");
        assert_eq!(pc.0.borrow().state.zone, "Pacific Standard Time");
    }

    #[test]
    fn fuso_certo_com_outro_nome_nao_se_troca() {
        let mut state = fresh();
        state.zone = "E. South America Standard Time".into();
        state.offset = Some(-180);
        state.time_source = "NTP".into();
        state.time_start = Some(3);
        let (mut bench, pc) = bench("nome", state);
        let mut order = order("clock");
        order.zone = "brasilia".into();
        assert_eq!(bench.run(&order).unwrap(), "Já estava certo");
        assert!(pc.0.borrow().acts.is_empty());
        assert_eq!(bench.chosen_offset(), Some(-180));
    }

    #[test]
    fn quem_muda_o_fuso_a_mao_leva_a_hora_junto() {
        let (mut bench, pc) = bench("junto", fresh());
        bench.measured(3_600_000);
        let mut order = order("clock");
        order.zone = "brasilia".into();
        let said = bench.run(&order).unwrap();
        assert!(said.contains("A hora foi acertada junto"), "{said}");
        let acts = pc.0.borrow().acts.clone();
        let both = Act::ZoneAndClock {
            zone: "SA Eastern Standard Time".into(),
            from: "Pacific Standard Time".into(),
            milliseconds: -3_600_000,
        };
        assert_eq!(acts[0], both);
        let script = act_script(&both);
        let (zone, clock) = (script.find("Zone ("), script.find("Set-Date"));
        assert!(zone.is_some() && zone < clock, "{script}");
        assert!(script.contains("ClearCachedData"));
    }

    #[test]
    fn so_o_que_esta_na_lista() {
        let (mut bench, pc) = bench("lista", fresh());
        assert_eq!(bench.run(&order("firewall")).unwrap_err(), OLD);
        let mut order = order("clock");
        order.zone = "'; Remove-Item C:\\ #".into();
        assert!(bench.run(&order).is_err());
        pc.0.borrow_mut().silent = true;
        assert_eq!(bench.run(&undo("usb")).unwrap_err(), SILENT);
        assert!(pc.0.borrow().acts.is_empty());
    }

    #[test]
    fn olhar_nao_grava_e_nome_de_fora_nao_vira_comando() {
        for script in [state_script(), firewall_script()] {
            for verb in [
                "Set-", "New-", "Remove-", "Stop-", "Start-", "Restart-", "/set", "sc.exe",
            ] {
                assert!(!script.contains(verb), "{verb}");
            }
            assert!(script.len() < 20_000);
            assert!(!script.contains("@NETS@") && !script.contains("@TIME@"));
        }
        let bad = "x';INVADIU;'";
        let acts = [
            Act::Zone(bad.into()),
            Act::ZoneAndClock {
                zone: bad.into(),
                from: bad.into(),
                milliseconds: 1,
            },
            Act::Time {
                source: Some(bad.into()),
                enabled: None,
                run: true,
            },
            Act::Power(vec![power(bad, Setting::Usb, false, 0)]),
        ];
        for act in &acts {
            assert!(!act_script(act).contains("INVADIU"));
        }
        let script = act_script(&Act::Power(vec![power(BALANCED, Setting::Usb, true, 1)]));
        assert!(script.contains(&format!(
            "powercfg /setdcvalueindex {BALANCED} {USB} {USB_NAP} 1;"
        )));
    }
}
