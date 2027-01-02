//! Quanto do Windows o PDV está usando, e a foto da hora em que ele reclama.
//!
//! O PDV mostra "Out of system resources", "Identificador inválido" ou "Canvas does not allow drawing" em
//! sequência, e só sai encerrado. O Windows dá a cada programa um limite de objetos de desenho e de janela.
//! Aqui se guarda a curva deles, para provar, ou negar, que o limite chegou. Só se lê: nada entra no PDV.

use serde::Serialize;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// De quanto em quanto se olha. São cinco perguntas ao Windows, sem abrir arquivo.
pub const LOOK_EVERY: Duration = Duration::from_secs(60);
/// De quanto em quanto uma leitura vai para o servidor: seis por hora.
pub const KEEP_EVERY: Duration = Duration::from_secs(10 * 60);
/// A partir daqui vale a foto, mesmo sem erro nenhum na tela.
const NEAR_PERCENT: u64 = 90;
/// Sem rede, ficam as mais novas: doze horas.
const MAX_READINGS: usize = 72;
const MAX_SHOTS: usize = 6;
/// O mesmo erro volta dezenas de vezes: a primeira foto é a que conta.
const SHOTS_PER_PDV: usize = 4;
const MAX_STEPS: usize = 30;
const MAX_STEP: usize = 120;

/// O padrão do Windows, quando ninguém mexeu no registro dele.
pub const DEFAULT_LIMIT: u32 = 10_000;
pub const LIMIT: &str = "limit";

/// Um PDV aberto, como o Windows conta. O que ele não disser é nulo, e nunca zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Load {
    pub pid: u32,
    /// Fica aqui: serve para conferir que é o PDV do webPosto.
    #[serde(skip)]
    pub path: String,
    /// Aberto há quantos segundos.
    pub open_for: u64,
    /// Objetos de desenho: fonte, pincel, imagem, tela.
    pub gdi: Option<u32>,
    /// Objetos de janela: janela, menu, ícone.
    pub user: Option<u32>,
    pub handles: Option<u32>,
    /// Memória só dele, em bytes.
    pub memory: Option<u64>,
    pub gdi_limit: u32,
    pub user_limit: u32,
}

impl Load {
    fn is_near(&self) -> bool {
        let near = |used: Option<u32>, limit: u32| {
            used.is_some_and(|used| u64::from(used) * 100 >= u64::from(limit) * NEAR_PERCENT)
        };
        near(self.gdi, self.gdi_limit) || near(self.user, self.user_limit)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reading {
    /// Há quantos segundos. Em segundos, e não em hora: o relógio do posto pode estar errado.
    pub ago: u64,
    #[serde(flatten)]
    pub load: Load,
}

/// Os números na hora do erro, e o que o PDV vinha fazendo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shot {
    /// A regra do catálogo que reconheceu o erro, ou `limit`.
    pub why: String,
    pub ago: u64,
    /// Nulo: o PDV já não estava aberto quando se olhou.
    pub load: Option<Load>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Nomes de função e de tela, do mais antigo para o mais novo. Nunca dado de venda.
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Told {
    pub readings: Vec<Reading>,
    pub shots: Vec<Shot>,
}

struct Seen {
    load: Load,
    at: Instant,
    kept_at: Instant,
    shots: Vec<String>,
}

#[derive(Default)]
pub struct Loads {
    seen: Vec<Seen>,
    looked_at: Option<Instant>,
    readings: VecDeque<(Instant, Load)>,
    shots: Vec<(Instant, Shot)>,
    steps: Steps,
}

impl Loads {
    pub fn is_due(&self, now: Instant) -> bool {
        self.looked_at
            .map_or(true, |at| now.saturating_duration_since(at) >= LOOK_EVERY)
    }

    /// Uma linha do registro do PDV.
    pub fn heard(&mut self, line: &str) {
        self.steps.push(line);
    }

    /// Os PDVs abertos agora.
    pub fn look(&mut self, open: Vec<Load>, version: Option<&str>, now: Instant) {
        self.looked_at = Some(now);
        let before = std::mem::take(&mut self.seen);
        let (still, gone): (Vec<_>, Vec<_>) = before
            .into_iter()
            .partition(|old| open.iter().any(|new| is_same(&old.load, new)));
        // Fechou: a última leitura é a que mostra até onde tinha chegado.
        for old in gone.into_iter().filter(|old| old.at > old.kept_at) {
            self.keep(old.at, old.load);
        }
        for load in open {
            let old = still.iter().find(|old| is_same(&old.load, &load));
            let due = old.map_or(true, |old| {
                now.saturating_duration_since(old.kept_at) >= KEEP_EVERY
            });
            if due {
                self.keep(now, load.clone());
            }
            let mut shots = old.map_or(vec![], |old| old.shots.clone());
            if load.is_near() {
                self.shoot(LIMIT, Some(&load), &mut shots, version, now);
            }
            self.seen.push(Seen {
                kept_at: old.filter(|_| !due).map_or(now, |old| old.kept_at),
                at: now,
                load,
                shots,
            });
        }
    }

    /// O PDV mostrou um destes erros. Chame depois de `look` com a leitura da hora.
    pub fn failed(&mut self, rule: &str, version: Option<&str>, now: Instant) {
        // Com dois abertos, o que está mais cheio é o mais provável.
        let worst = (0..self.seen.len()).max_by_key(|i| self.seen[*i].load.gdi);
        let Some(worst) = worst else {
            self.shoot(rule, None, &mut vec![], version, now);
            return;
        };
        let load = self.seen[worst].load.clone();
        let mut shots = std::mem::take(&mut self.seen[worst].shots);
        self.shoot(rule, Some(&load), &mut shots, version, now);
        self.seen[worst].shots = shots;
    }

    fn shoot(
        &mut self,
        why: &str,
        load: Option<&Load>,
        taken: &mut Vec<String>,
        version: Option<&str>,
        now: Instant,
    ) {
        let again = taken.iter().any(|w| w == why);
        if again || taken.len() >= SHOTS_PER_PDV || self.shots.len() >= MAX_SHOTS {
            return;
        }
        taken.push(why.to_owned());
        let shot = Shot {
            why: why.to_owned(),
            ago: 0,
            load: load.cloned(),
            version: version.map(str::to_owned),
            steps: self.steps.told(),
        };
        self.shots.push((now, shot));
    }

    fn keep(&mut self, at: Instant, load: Load) {
        if self.readings.len() >= MAX_READINGS {
            self.readings.pop_front();
        }
        self.readings.push_back((at, load));
    }

    /// O que falta contar. Nulo: nada.
    pub fn told(&self, now: Instant) -> Option<Told> {
        if self.readings.is_empty() && self.shots.is_empty() {
            return None;
        }
        let ago = |at: &Instant| now.saturating_duration_since(*at).as_secs();
        Some(Told {
            readings: self
                .readings
                .iter()
                .map(|(at, load)| Reading {
                    ago: ago(at),
                    load: load.clone(),
                })
                .collect(),
            shots: self
                .shots
                .iter()
                .map(|(at, shot)| Shot {
                    ago: ago(at),
                    ..shot.clone()
                })
                .collect(),
        })
    }

    /// O servidor recebeu.
    pub fn delivered(&mut self) {
        self.readings.clear();
        self.shots.clear();
    }
}

/// O Windows reaproveita o número de um programa que fechou: aberto há menos tempo que antes, é outro.
fn is_same(old: &Load, new: &Load) -> bool {
    old.pid == new.pid && new.open_for >= old.open_for
}

/// As últimas linhas do registro do PDV, só com o que é nome de programa.
#[derive(Default)]
struct Steps(VecDeque<(String, u32)>);

impl Steps {
    fn push(&mut self, line: &str) {
        let Some(step) = step(line) else {
            return;
        };
        // O PDV repete a mesma linha a cada segundo enquanto espera.
        if let Some((_, times)) = self.0.back_mut().filter(|(last, _)| *last == step) {
            *times += 1;
            return;
        }
        if self.0.len() >= MAX_STEPS {
            self.0.pop_front();
        }
        self.0.push_back((step, 1));
    }

    fn told(&self) -> Vec<String> {
        self.0
            .iter()
            .map(|(step, times)| match times {
                1 => step.clone(),
                _ => format!("{step} ({times} vezes)"),
            })
            .collect()
    }
}

/// As mensagens que interessam, como o PDV as escreve. Qualquer outra pode trazer dado de cliente.
const MESSAGES: [&str; 11] = [
    "out of system resources",
    "canvas does not allow drawing",
    "identificador invalido",
    "identificador e invalido",
    "the handle is invalid",
    "invalid operation in gdi+",
    "parametro incorreto",
    "the parameter is incorrect",
    "out of memory",
    "recursos de memoria insuficientes",
    "not enough storage is available",
];
/// O bloco que o PDV escreve a cada erro.
const LABELS: [&str; 5] = ["classe excecao", "formulario", "unit", "acao", "componente"];

fn step(line: &str) -> Option<String> {
    // A hora não entra: a foto já diz quando foi.
    let text = line
        .get(19..)
        .filter(|_| line.as_bytes().get(4) == Some(&b'-'))
        .unwrap_or(line)
        .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ' '));
    if let Some((label, value)) = text.split_once(':') {
        let label = fold(label.trim_end_matches(['.', ' ']));
        if label == "excecao" {
            return Some(format!("excecao: {}", message(value.trim())));
        }
        if LABELS.contains(&label.as_str()) {
            let value = value.trim();
            // Estes dois o Delphi é que preenche: nunca são texto digitado por alguém.
            let own = matches!(label.as_str(), "unit" | "classe excecao") && is_plain(value);
            let shown = if own || is_code(value) {
                value
            } else {
                "(outro)"
            };
            return Some(cut(format!("{label}: {shown}")));
        }
    }
    let names: Vec<_> = text
        .split(|c: char| c.is_whitespace() || matches!(c, ':' | '=' | ',' | ';' | '(' | ')'))
        .filter(|word| is_code(word))
        .take(3)
        .collect();
    (!names.is_empty()).then(|| cut(names.join(" ")))
}

fn message(text: &str) -> String {
    let folded = fold(text);
    if folded.starts_with("access violation at address") {
        // Endereço de memória do próprio programa: é com ele que a Quality acha a linha.
        let plain = |c: char| c.is_ascii_alphanumeric() || " '._".contains(c);
        return cut(text.chars().filter(|c| plain(*c)).collect());
    }
    MESSAGES
        .iter()
        .find(|known| folded.contains(*known))
        .map_or("(outro erro)", |known| known)
        .to_owned()
}

/// Nome que um programador dá: `Tform_principal.tmrTimer`, `EnviandoNfce`. Nome de gente, placa e
/// documento não têm esse jeito.
fn is_code(word: &str) -> bool {
    let letters = word.chars().filter(char::is_ascii_alphabetic).count();
    let digits = word.chars().filter(char::is_ascii_digit).count();
    let humps = word
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase());
    let class = word.starts_with("Tform_") || word.starts_with("Tfrm") || word.starts_with("Tdm");
    let joined = word.contains('_') && word.chars().any(|c| c.is_ascii_lowercase());
    word.len() <= 80
        && is_plain(word)
        && letters >= 4
        && digits <= 3
        && (class || humps || joined || is_exception(word))
}

fn is_plain(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_alphabetic())
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

fn is_exception(word: &str) -> bool {
    word.starts_with('E') && word.as_bytes().get(1).is_some_and(u8::is_ascii_uppercase) && {
        word.chars().any(|c| c.is_ascii_lowercase())
    }
}

fn cut(text: String) -> String {
    text.chars().take(MAX_STEP).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn load(pid: u32, open_for: u64, gdi: u32) -> Load {
        Load {
            pid,
            path: String::new(),
            open_for,
            gdi: Some(gdi),
            user: Some(300),
            handles: Some(900),
            memory: Some(200 << 20),
            gdi_limit: DEFAULT_LIMIT,
            user_limit: DEFAULT_LIMIT,
        }
    }
    const MINUTE: Duration = Duration::from_secs(60);

    fn gdis(loads: &Loads, now: Instant) -> Vec<u32> {
        let told = loads.told(now).map_or(vec![], |told| told.readings);
        told.iter().filter_map(|r| r.load.gdi).collect()
    }

    #[test]
    fn seis_leituras_por_hora_e_a_ultima_antes_de_fechar() {
        let start = Instant::now();
        let mut loads = Loads::default();
        for minute in 0..25u32 {
            let now = start + MINUTE * minute;
            assert!(loads.is_due(now));
            loads.look(
                vec![load(7, u64::from(minute) * 60, 1_000 + minute)],
                None,
                now,
            );
            assert!(!loads.is_due(now + Duration::from_secs(10)));
        }
        let closed = start + MINUTE * 25;
        assert_eq!(gdis(&loads, closed), [1_000, 1_010, 1_020]);
        loads.look(vec![], None, closed);
        assert_eq!(gdis(&loads, closed), [1_000, 1_010, 1_020, 1_024]);
        assert_eq!(loads.told(closed).unwrap().readings[3].ago, 60);
        loads.delivered();
        assert_eq!(loads.told(closed), None);
    }

    #[test]
    fn numero_reaproveitado_e_outro_pdv() {
        let start = Instant::now();
        let mut loads = Loads::default();
        loads.look(vec![load(7, 5_000, 9_500)], None, start);
        loads.look(vec![load(7, 20, 400)], None, start + MINUTE);
        assert_eq!(gdis(&loads, start + MINUTE), [9_500, 400]);
        // E a foto de perto do limite era só do primeiro.
        assert_eq!(loads.told(start).unwrap().shots.len(), 1);
    }

    #[test]
    fn perto_do_limite_tira_uma_foto_so() {
        let start = Instant::now();
        let mut loads = Loads::default();
        loads.heard("2027-01-02 10:00:00.123 Tform_principal.tmrTempoTimer");
        loads.look(vec![load(7, 60, 8_999)], Some("26.06.7.5"), start);
        assert_eq!(loads.told(start).unwrap().shots, []);
        for minute in 1..5 {
            let now = start + MINUTE * minute;
            let open = vec![load(7, 60 + 60 * u64::from(minute), 9_000)];
            loads.look(open, Some("26.06.7.5"), now);
        }
        let shots = loads.told(start + MINUTE * 5).unwrap().shots;
        assert_eq!(shots.len(), 1);
        assert_eq!((shots[0].why.as_str(), shots[0].ago), (LIMIT, 240));
        assert_eq!(shots[0].version.as_deref(), Some("26.06.7.5"));
        assert_eq!(shots[0].steps, ["Tform_principal.tmrTempoTimer"]);
    }

    #[test]
    fn quem_mudou_o_limite_do_windows_nao_recebe_foto_antes_da_hora() {
        let now = Instant::now();
        let mut loads = Loads::default();
        let wide = Load {
            gdi_limit: 20_000,
            ..load(7, 60, 12_000)
        };
        loads.look(vec![wide], None, now);
        assert_eq!(loads.told(now).unwrap().shots, []);
    }

    #[test]
    fn o_mesmo_erro_repetido_e_uma_foto_e_outro_erro_e_outra() {
        let now = Instant::now();
        let mut loads = Loads::default();
        loads.look(vec![load(7, 60, 700), load(8, 60, 5_000)], None, now);
        for rule in ["screen-canvas", "screen-canvas", "screen-handle"] {
            loads.failed(rule, None, now);
        }
        let shots = loads.told(now).unwrap().shots;
        let whys: Vec<_> = shots.iter().map(|s| s.why.as_str()).collect();
        assert_eq!(whys, ["screen-canvas", "screen-handle"]);
        // O mais cheio dos dois.
        assert!(shots
            .iter()
            .all(|s| s.load.as_ref().map(|l| l.pid) == Some(8)));
    }

    #[test]
    fn sem_pdv_aberto_a_foto_sai_sem_numeros() {
        let now = Instant::now();
        let mut loads = Loads::default();
        loads.failed("screen-canvas", None, now);
        assert_eq!(loads.told(now).unwrap().shots[0].load, None);
    }

    #[test]
    fn sem_rede_ficam_as_mais_novas() {
        let start = Instant::now();
        let mut loads = Loads::default();
        for i in 0..100u32 {
            loads.look(
                vec![load(7, u64::from(i) * 600, i)],
                None,
                start + KEEP_EVERY * i,
            );
        }
        let kept = gdis(&loads, start + KEEP_EVERY * 100);
        assert_eq!((kept.len(), kept[0], kept[71]), (72, 28, 99));
    }

    #[test]
    fn os_passos_so_levam_nome_de_programa() {
        let at = "2027-01-02 10:13:17.102 ";
        for (line, wanted) in [
            (
                "Tform_principal.tmrLogoffAutomaticoTimer",
                Some("Tform_principal.tmrLogoffAutomaticoTimer"),
            ),
            (
                "EnvioNFCeAssincrono - EnviandoNfce - Finalizado",
                Some("EnvioNFCeAssincrono EnviandoNfce"),
            ),
            (
                "Exceção.........: Out of system resources",
                Some("excecao: out of system resources"),
            ),
            (
                "Excecao.........: Identificador inválido",
                Some("excecao: identificador invalido"),
            ),
            (
                "Classe Exceção..: EOutOfResources",
                Some("classe excecao: EOutOfResources"),
            ),
            (
                "Formulário......: Tform_input_pagamento",
                Some("formulario: Tform_input_pagamento"),
            ),
            ("Unit............: Vcl.Graphics", Some("unit: Vcl.Graphics")),
            // Nada disto pode sair do posto.
            (
                "Exceção.........: CPF 123.456.789-09 do cliente José Pereira inválido",
                Some("excecao: (outro erro)"),
            ),
            ("Componente......: MARIA SOUZA", Some("componente: (outro)")),
            ("Cliente: JOSE DA SILVA CPF 12345678909", None),
            ("Cliente Maria Souza placa ABC1D23", None),
            ("Valor recebido R$ 150,00", None),
            ("12345678901234567890123456789012345678901234", None),
            ("", None),
        ] {
            assert_eq!(step(&format!("{at}{line}")).as_deref(), wanted, "{line}");
        }
        let violation = "Exceção: Access violation at address 00527487 in module 'QualityPDV_PAF.exe'. Read of address 31E8003C";
        assert!(step(&format!("{at}{violation}"))
            .unwrap()
            .contains("00527487"));
    }

    #[test]
    fn a_espera_do_pdv_nao_apaga_o_que_veio_antes() {
        let mut steps = Steps::default();
        steps.push("2027-01-02 10:00:00 ExibeQrCode");
        for _ in 0..500 {
            steps.push("2027-01-02 10:00:01 Tform_principal.tmrLogoffAutomaticoTimer");
        }
        assert_eq!(
            steps.told(),
            [
                "ExibeQrCode",
                "Tform_principal.tmrLogoffAutomaticoTimer (500 vezes)"
            ]
        );
        for i in 0..200 {
            steps.push(if i % 2 == 0 { "TelaUm" } else { "TelaDois" });
        }
        assert_eq!(steps.told().len(), MAX_STEPS);
    }
}
