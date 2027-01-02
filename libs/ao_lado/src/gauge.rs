//! O medidor de tanque: o que o Pulser escreve no registro a cada leitura.
//!
//! O banco do posto não serve de prova: há posto em que ele mede e o banco continua vazio.

use serde::Serialize;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// Posto tem até uma dúzia. Mais que isto é outra coisa no registro.
const MAX_TANKS: usize = 20;
const MAX_NAME: usize = 40;
/// Litros. Nenhum tanque de posto chega perto.
const MAX_VOLUME: f64 = 1_000_000.0;
/// Tanque que saiu do medidor some da lista em um dia.
const FORGET: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tank {
    pub number: u32,
    pub name: String,
    pub capacity: Option<f64>,
    pub volume: f64,
    pub water: Option<f64>,
    pub temperature: Option<f64>,
    /// No relógio do posto, como o registro escreve.
    pub at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gauge {
    /// Há quantos segundos saiu a última medição. Em segundos, e não em hora: o relógio do posto pode
    /// estar errado. Nulo: nenhuma desde que o vigia olha.
    pub ago: Option<u64>,
    pub tanks: Vec<Tank>,
}

/// A última medição de cada tanque.
#[derive(Default)]
pub struct Gauged {
    tanks: BTreeMap<u32, (Tank, Instant)>,
    last: Option<Instant>,
}

impl Gauged {
    pub fn read(&mut self, line: &str, at: Option<&str>, now: Instant) {
        let Some(tank) = tank(line, at) else { return };
        self.last = Some(now);
        if self.tanks.len() < MAX_TANKS || self.tanks.contains_key(&tank.number) {
            self.tanks.insert(tank.number, (tank, now));
        }
    }

    pub fn told(&mut self, now: Instant) -> Gauge {
        self.tanks
            .retain(|_, (_, seen)| now.duration_since(*seen) < FORGET);
        Gauge {
            ago: self.last.map(|at| now.duration_since(at).as_secs()),
            tanks: self.tanks.values().map(|(tank, _)| tank.clone()).collect(),
        }
    }
}

/// `Tanque: 1, Nome: TQ1, Produto: 3, ..., Capacidade: 10553, ..., GaugeVolume: 1963,2425, ...`
///
/// Visto com a EZTech. Linha de outro jeito não vira número: sem número, nome e volume, é nada. O
/// `TheoVolume` fica de fora: vem negativo no posto em que se viu.
fn tank(line: &str, at: Option<&str>) -> Option<Tank> {
    let line = &line[line.find("Tanque: ")?..];
    let (head, rest) = line.split_once(", Nome: ")?;
    let number = head.strip_prefix("Tanque: ")?.trim().parse().ok()?;
    // O nome é digitado por gente, e pode ter vírgula.
    let (name, rest) = rest.split_once(", Produto: ")?;
    let field = |key: &str| {
        rest.split(", ")
            .find_map(|piece| piece.strip_prefix(key)?.strip_prefix(": "))
            .and_then(decimal)
    };
    let litres = |key| field(key).filter(|v| (0.0..=MAX_VOLUME).contains(v));
    Some(Tank {
        number,
        name: name.trim().chars().take(MAX_NAME).collect(),
        capacity: litres("Capacidade").filter(|v| *v > 0.0),
        volume: litres("GaugeVolume")?,
        water: litres("GaugeWaterVolume"),
        temperature: field("GaugeTemperature").filter(|t| (-20.0..=100.0).contains(t)),
        at: at.map(str::to_owned),
    })
}

/// `1963,2425`. Com ponto também vale; com os dois, não se sabe qual é qual.
fn decimal(text: &str) -> Option<f64> {
    let text = text.trim();
    let plain = |c: char| c.is_ascii_digit() || matches!(c, ',' | '.' | '-');
    if text.is_empty() || !text.chars().all(plain) || (text.contains(',') && text.contains('.')) {
        return None;
    }
    text.replace(',', ".").parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "2027-01-01 22:19:04.120 Tanque: 1, Nome: TQ1 ET, Produto: 3, Tipo: 4, Capacidade: 10553, Diametro: 2,549, TheoVolume: -812,5, GaugeVolume: 1963,2425, GaugeTCVolume: 1920,1, GaugeUllage: 8589,7575, GaugeTemperature: 36,5, GaugeLevel: 0,63, GaugeWaterVolume: 144,1595, GaugeWaterLevel: 0,1032, GaugeID: 1, ProbeNo: 1, GaugeAlarmsMask: 0";

    #[test]
    fn le_a_linha_do_tanque() {
        let at = Some("2027-01-01 22:19:04");
        assert_eq!(
            tank(LINE, at),
            Some(Tank {
                number: 1,
                name: "TQ1 ET".to_owned(),
                capacity: Some(10553.0),
                volume: 1963.2425,
                water: Some(144.1595),
                temperature: Some(36.5),
                at: at.map(str::to_owned),
            })
        );
        let named = LINE.replace("TQ1 ET", "S10, fundo");
        assert_eq!(tank(&named, at).unwrap().name, "S10, fundo");
        assert_eq!(tank(LINE, None).unwrap().at, None);
    }

    #[test]
    fn o_que_nao_casa_nao_vira_numero() {
        for bad in [
            "2027-01-01 22:19:04.120 Ler Tanques".to_owned(),
            LINE.replace("GaugeVolume: 1963,2425", "GaugeVolume: -1,5"),
            LINE.replace("GaugeVolume: 1963,2425", "GaugeVolume: NAN"),
            LINE.replace("GaugeVolume: 1963,2425", "GaugeVolume: 1.963,24"),
            LINE.replace("GaugeVolume: 1963,2425, ", ""),
            LINE.replace("Tanque: 1,", "Tanque: A,"),
            LINE.replace(", Nome:", ", Descricao:"),
        ] {
            assert_eq!(tank(&bad, None), None, "{bad}");
        }
        // O que falta fica sem número, e o resto vale.
        let less = LINE
            .replace("GaugeWaterVolume", "Agua")
            .replace("Capacidade: 10553", "Capacidade: 0");
        let less = tank(&less, None).unwrap();
        assert_eq!((less.water, less.capacity), (None, None));
    }

    #[test]
    fn fica_com_a_ultima_de_cada_um_e_com_limite() {
        let (mut seen, start) = (Gauged::default(), Instant::now());
        assert_eq!(
            seen.told(start),
            Gauge {
                ago: None,
                tanks: vec![]
            }
        );
        for n in 1..=30 {
            seen.read(
                &LINE.replace("Tanque: 1,", &format!("Tanque: {n},")),
                None,
                start,
            );
        }
        let later = start + Duration::from_secs(60);
        seen.read(&LINE.replace("1963,2425", "1900"), None, later);
        let told = seen.told(later + Duration::from_secs(5));
        assert_eq!((told.ago, told.tanks.len()), (Some(5), MAX_TANKS));
        assert_eq!(told.tanks[0].volume, 1900.0);
        // Os outros saíram do medidor.
        let day = seen.told(start + FORGET);
        assert_eq!(day.tanks.len(), 1);
    }
}
