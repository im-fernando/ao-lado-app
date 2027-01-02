//! Há quanto tempo ninguém usa o webPosto deste computador: é o que deixa o reinício da semana acontecer.
//!
//! Linha nova no registro do PDV não prova uso. Há posto em que ele escreve a mesma linha a cada segundo, de
//! madrugada, sem ninguém. Aqui cada linha tem de ser conhecida, ou voltar sempre no mesmo intervalo, para não
//! contar. Na dúvida conta: reiniciar com venda na tela é pior que esperar outra semana.

use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

/// O que mostrou gente usando, do mais forte para o mais fraco.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sign {
    Selling,
    /// Uma tela aberta no PDV, além da principal.
    Screen,
    /// Tecla ou mouse.
    Typing,
    /// Uma linha que ninguém explicou ainda.
    Unsure,
}
const SIGNS: usize = 4;

/// O que se vê do PDV e de quem está no Windows, sem entrar em nada.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Desk {
    /// Há quantos segundos foi a última tecla ou movimento do mouse. Nulo: o Windows não disse.
    pub idle: Option<u64>,
    pub windows: Vec<Window>,
}

/// Uma janela visível de um programa com o nome do PDV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    /// O programa dono dela.
    pub path: String,
    /// O nome que o programador deu ao tipo da janela.
    pub class: String,
    /// Está dentro de outra.
    pub inside: bool,
}

/// O que o PDV mostra parado, esperando alguém. Qualquer outra janela solta é uma tela aberta.
const AT_REST: [&str; 9] = [
    "tform_principal",
    "tform_principal_pdvnovo",
    "tform_abertura",
    "tform_login",
    "tform_input_login",
    // Não são telas: a do próprio programa, e as dicas do Windows.
    "tapplication",
    "thintwindow",
    "tooltips_class32",
    "ime",
];
/// A lista de itens da venda. Com o caixa livre, o PDV a esconde.
const SALE: &str = "tform_visualizacao_venda";

/// Escritas pelo relógio do PDV, com ou sem gente.
const ROUTINE: [&str; 2] = [
    "tform_principal.tmrlogoffautomaticotimer",
    "tform_principal.tmrtempotimer",
];
/// Provam venda por mais regular que seja o intervalo.
const SALE_LINES: [&str; 8] = [
    "pagamento",
    "impressao_nfce",
    "abastecimento_pendente",
    "finalizarvenda",
    "finalizavenda",
    "gravavenda",
    "iniciarnovavenda",
    "status codigo: 100",
];

pub struct Activity {
    /// Desde quando se olha. De antes disto não se sabe.
    since: Option<Instant>,
    seen: [Option<Instant>; SIGNS],
    rhythms: HashMap<String, Rhythm>,
    /// A linha de antes era rotina, e a que vem sem hora é continuação dela.
    after_routine: bool,
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            since: None,
            seen: [None; SIGNS],
            rhythms: HashMap::new(),
            after_routine: false,
        }
    }
}

impl Activity {
    /// Chame a cada volta, antes do resto.
    pub fn begin(&mut self, now: Instant) {
        self.since.get_or_insert(now);
    }

    fn note(&mut self, sign: Sign, at: Instant) {
        let seen = &mut self.seen[sign as usize];
        *seen = Some(seen.map_or(at, |before| before.max(at)));
    }

    /// Uma linha nova. `folded`: em minúsculas e sem acento. `at`: a data e a hora escritas nela.
    pub fn heard(&mut self, part: &str, folded: &str, at: Option<&str>, now: Instant) {
        match part {
            "pumps" if is_fueling(folded) => self.note(Sign::Selling, now),
            "fiscal" if folded.contains("status codigo: 100") => self.note(Sign::Selling, now),
            "pdv" => {
                let sells = SALE_LINES.iter().any(|known| folded.contains(known));
                let routine = !sells
                    && match at {
                        Some(at) => {
                            ROUTINE.iter().any(|known| folded.contains(known))
                                || self.is_regular(folded, at)
                        }
                        None => self.after_routine,
                    };
                self.after_routine = routine;
                if !routine {
                    let sign = if sells { Sign::Selling } else { Sign::Unsure };
                    self.note(sign, now);
                }
            }
            _ => {}
        }
    }

    fn is_regular(&mut self, folded: &str, at: &str) -> bool {
        let Some(second) = second_of(at) else {
            return false;
        };
        let shape = shape(folded);
        if self.rhythms.len() >= MAX_SHAPES && !self.rhythms.contains_key(&shape) {
            let oldest = self.rhythms.iter().min_by_key(|(_, r)| r.last);
            if let Some(oldest) = oldest.map(|(shape, _)| shape.clone()) {
                self.rhythms.remove(&oldest);
            }
        }
        self.rhythms.entry(shape).or_default().beats(second)
    }

    /// O que está na tela agora. `is_ours`: o arquivo é o PDV da pasta do webPosto.
    pub fn looked(&mut self, desk: &Desk, is_ours: impl Fn(&str) -> bool, now: Instant) {
        let since = self.since;
        if let Some(at) = desk
            .idle
            .and_then(|idle| now.checked_sub(Duration::from_secs(idle)))
        {
            // De antes de começar a olhar não acrescenta nada.
            if since.map_or(true, |since| at > since) {
                self.note(Sign::Typing, at);
            }
        }
        for window in desk.windows.iter().filter(|w| is_ours(&w.path)) {
            let class = window.class.to_lowercase();
            if class == SALE {
                self.note(Sign::Selling, now);
            } else if !window.inside && !AT_REST.contains(&class.as_str()) {
                self.note(Sign::Screen, now);
            }
        }
    }

    /// Há quanto tempo ninguém usa, e o que foi a última coisa vista. Sem nada visto, conta desde quando se olha.
    /// `agreed`: alguém apertou OK no aviso, e essa tecla não é uso.
    pub fn quiet(&self, now: Instant, agreed: bool) -> (Duration, Option<Sign>) {
        let all = [Sign::Selling, Sign::Screen, Sign::Typing, Sign::Unsure];
        let last = all
            .into_iter()
            .filter(|sign| !(agreed && *sign == Sign::Typing))
            .filter_map(|sign| Some((self.seen[sign as usize]?, sign)))
            // No mesmo instante, vale o mais forte.
            .max_by_key(|(at, sign)| (*at, std::cmp::Reverse(*sign)));
        match (last, self.since) {
            (Some((at, sign)), _) => (now.saturating_duration_since(at), Some(sign)),
            (None, Some(since)) => (now.saturating_duration_since(since), None),
            (None, None) => (Duration::ZERO, None),
        }
    }
}

/// O abastecimento gravado, ou um bico abastecendo (`A`) ou terminando (`C`): uma letra por bico.
fn is_fueling(folded: &str) -> bool {
    if folded.contains("insert into abastecimentos") {
        return true;
    }
    folded
        .split_once("vstatusnovo =")
        .is_some_and(|(_, nozzles)| nozzles.trim_start().contains(['a', 'c']))
}

const MAX_SHAPES: usize = 200;
/// Quantas vezes seguidas precisa voltar no mesmo intervalo para se acreditar que é um relógio.
const BEATS: usize = 8;

/// De quanto em quanto uma linha volta.
#[derive(Default)]
struct Rhythm {
    last: i64,
    gaps: VecDeque<i64>,
}

impl Rhythm {
    /// Verdadeiro: esta também veio na hora dela. Um engasgo do computador atrasa uma e encurta a seguinte, e
    /// isso se perdoa.
    fn beats(&mut self, second: i64) -> bool {
        let gap = second - std::mem::replace(&mut self.last, second);
        // Várias no mesmo segundo são uma só.
        if gap == 0 {
            return self.is_steady();
        }
        if !(1..=24 * 60 * 60).contains(&gap) {
            // A primeira vez, ou mexeram no relógio.
            self.gaps.clear();
            return false;
        }
        if self.gaps.len() >= BEATS {
            self.gaps.pop_front();
        }
        self.gaps.push_back(gap);
        self.is_steady()
    }

    fn is_steady(&self) -> bool {
        if self.gaps.len() < BEATS {
            return false;
        }
        let mut sorted: Vec<_> = self.gaps.iter().copied().collect();
        sorted.sort_unstable();
        let usual = sorted[BEATS / 2];
        let slack = (usual / 20).max(1);
        let off = sorted.iter().filter(|gap| (**gap - usual).abs() > slack);
        off.count() <= 2
    }
}

/// A linha sem o que muda de uma vez para outra.
fn shape(folded: &str) -> String {
    let text = folded.get(19..).unwrap_or(folded);
    let mut out = String::new();
    for c in text.chars().take(120) {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

/// `2026-12-30 18:00:30` em segundos, só para medir a distância entre duas.
fn second_of(at: &str) -> Option<i64> {
    let number = |from: usize, to: usize| at.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    // O ano começa em março: o dia que sobra em fevereiro fica no fim.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day;
    Some(days * 86_400 + number(11, 13)? * 3_600 + number(14, 16)? * 60 + number(17, 19)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(second: u64) -> String {
        format!(
            "2027-01-03 {:02}:{:02}:{:02}",
            second / 3_600,
            second / 60 % 60,
            second % 60
        )
    }
    /// Cada segundo do registro é um segundo de verdade.
    struct Night {
        activity: Activity,
        start: Instant,
    }
    impl Night {
        fn new() -> Self {
            let start = Instant::now();
            let mut activity = Activity::default();
            activity.begin(start);
            Self { activity, start }
        }
        fn at(&self, second: u64) -> Instant {
            self.start + Duration::from_secs(second)
        }
        fn say(&mut self, second: u64, text: &str) {
            let (when, now) = (stamp(second), self.at(second));
            let line = format!("{when}.123 {}", text.to_lowercase());
            self.activity.heard("pdv", &line, Some(&when), now);
        }
        fn quiet(&self, second: u64) -> (u64, Option<Sign>) {
            let (quiet, sign) = self.activity.quiet(self.at(second), false);
            (quiet.as_secs(), sign)
        }
    }

    #[test]
    fn o_relogio_do_pdv_a_cada_segundo_nao_e_uso() {
        let mut night = Night::new();
        for second in 0..1_200 {
            night.say(second, "Tform_principal.tmrLogoffAutomaticoTimer");
        }
        assert_eq!(night.quiet(1_200), (1_200, None));
    }

    #[test]
    fn rotina_desconhecida_deixa_de_contar_quando_se_mostra_regular() {
        for every in [1, 15, 300] {
            let mut night = Night::new();
            for beat in 0..40 {
                // Um engasgo no meio não desfaz o que se aprendeu.
                let late = if beat == 20 { every / 2 } else { 0 };
                night.say(beat * every + late, &format!("Consulta periodica {beat}"));
            }
            let (quiet, sign) = night.quiet(40 * every);
            assert_eq!(sign, Some(Sign::Unsure));
            // Só as primeiras contaram.
            assert!(quiet >= 30 * every, "{every}: {quiet}");
        }
    }

    #[test]
    fn linha_desconhecida_e_solta_conta() {
        let mut night = Night::new();
        for second in [10, 400, 470, 900, 2_000, 2_060, 3_500] {
            night.say(second, "Alguma coisa nova");
            assert_eq!(night.quiet(second), (0, Some(Sign::Unsure)));
        }
    }

    #[test]
    fn linha_sem_hora_segue_a_de_cima() {
        let mut night = Night::new();
        let now = night.at(50);
        night.say(40, "Tform_principal.tmrLogoffAutomaticoTimer");
        night.activity.heard("pdv", "  continua", None, now);
        assert_eq!(night.quiet(50), (50, None));
        night.say(50, "Alguma coisa nova");
        let now = night.at(60);
        night.activity.heard("pdv", "  continua", None, now);
        assert_eq!(night.quiet(60), (0, Some(Sign::Unsure)));
    }

    #[test]
    fn venda_no_meio_do_relogio_conta_mesmo_regular() {
        let mut night = Night::new();
        for second in 0..3_000 {
            night.say(second, "Tform_principal.tmrLogoffAutomaticoTimer");
            if second % 60 == 0 && second < 1_200 {
                night.say(
                    second,
                    "impressao_nfce: Essa tela será fechada em 3 segundo(s)!!!",
                );
            }
        }
        assert_eq!(night.quiet(3_000), (1_860, Some(Sign::Selling)));
    }

    #[test]
    fn bico_abastecendo_conta_e_bico_parado_nao() {
        for (line, uses) in [
            ("vstatusnovo =bbabbbbb", true),
            ("vstatusnovo =llcl", true),
            ("vstatusnovo =bbbbbbbb", false),
            ("vstatusnovo =llllffll", false),
            (
                "sql-update: update concentrador set con_ds_stringstatus = 'bbbb;'",
                false,
            ),
            ("insert into abastecimentos (controle", true),
        ] {
            assert_eq!(is_fueling(line), uses, "{line}");
        }
    }

    const PDV: &str = r"C:\Quality\QualityPDV_PAF.exe";
    fn desk(idle: Option<u64>, windows: &[(&str, bool)]) -> Desk {
        let window = |(class, inside): &(&str, bool)| Window {
            path: PDV.to_owned(),
            class: (*class).to_owned(),
            inside: *inside,
        };
        Desk {
            idle,
            windows: windows.iter().map(window).collect(),
        }
    }

    #[test]
    fn venda_na_tela_conta_enquanto_estiver_la() {
        let main = ("Tform_principal_pdvnovo", false);
        for (windows, sign) in [
            (vec![main], None),
            (vec![main, ("Tform_login", false)], None),
            (vec![main, ("TPanel", true)], None),
            (
                vec![main, ("Tform_visualizacao_venda", true)],
                Some(Sign::Selling),
            ),
            (
                vec![main, ("Tform_input_pagamento", false)],
                Some(Sign::Screen),
            ),
            // Um aviso do Windows aberto pelo PDV, e uma tela que ninguém conhece.
            (vec![main, ("#32770", false)], Some(Sign::Screen)),
            (vec![("TfrmTelaNova", false)], Some(Sign::Screen)),
        ] {
            let mut night = Night::new();
            for minute in 0..60 {
                let now = night.at(minute * 60);
                let seen = desk(None, &windows);
                night.activity.looked(&seen, |path| path == PDV, now);
            }
            let wanted = if sign.is_some() { 0 } else { 59 * 60 };
            assert_eq!(night.quiet(59 * 60), (wanted, sign), "{windows:?}");
        }
    }

    #[test]
    fn janela_de_outro_programa_nao_conta() {
        let mut night = Night::new();
        let now = night.at(100);
        let seen = desk(None, &[("Tform_input_pagamento", false)]);
        night.activity.looked(&seen, |_| false, now);
        assert_eq!(night.quiet(100), (100, None));
    }

    #[test]
    fn tecla_ou_mouse_conta_e_o_ok_do_aviso_nao() {
        let mut night = Night::new();
        let now = night.at(3_600);
        // Mais antigo do que se olha: não diz nada.
        let seen = desk(Some(9_000), &[]);
        night.activity.looked(&seen, |_| true, now);
        assert_eq!(night.quiet(3_600), (3_600, None));
        let seen = desk(Some(40), &[]);
        night.activity.looked(&seen, |_| true, now);
        assert_eq!(night.quiet(3_600), (40, Some(Sign::Typing)));
        let (quiet, sign) = night.activity.quiet(now, true);
        assert_eq!((quiet.as_secs(), sign), (3_600, None));
    }

    #[test]
    fn as_horas_atravessam_o_mes_e_o_ano() {
        let apart = |a: &str, b: &str| second_of(b).unwrap() - second_of(a).unwrap();
        assert_eq!(apart("2026-12-31 23:59:59", "2027-01-01 00:00:01"), 2);
        assert_eq!(apart("2028-02-28 12:00:00", "2028-03-01 12:00:00"), 172_800);
        assert_eq!(second_of("lixo"), None);
    }

    #[test]
    fn nao_guarda_linhas_sem_fim() {
        let mut night = Night::new();
        for i in 0..1_000u64 {
            let name = (0..8).map(|b| if i >> b & 1 == 1 { 'x' } else { 'y' });
            night.say(
                i,
                &format!(
                    "{} {}",
                    name.collect::<String>(),
                    "z".repeat(i as usize % 9)
                ),
            );
        }
        assert!(night.activity.rhythms.len() <= MAX_SHAPES);
    }
}
