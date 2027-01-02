//! O que o próprio disco anota de si. Só se lê.
//!
//! Cada fabricante dá o seu sentido a cada número: o que não é certo para aquele modelo fica vazio, e
//! vazio é "não sei", nunca "está bom". As fontes estão em `docs/pesquisa/saude-do-disco.md`, no
//! repositório do servidor. Nenhuma tabela foi copiada dos programas estudados.

use crate::tune::Kind;
use serde::Serialize;

/// Números da vida toda do disco, menos onde se diz outra coisa.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Smart {
    /// Blocos que estragaram depois da fábrica, e o disco trocou por reserva.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retired: Option<u64>,
    /// Do HD: os que ele não consegue ler agora.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<u64>,
    /// Leituras que voltaram com erro, sem correção.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uncorrected: Option<u64>,
    /// Dados que chegaram estragados pelo cabo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crc: Option<u64>,
    /// Tropeços do sinal entre o disco e a placa. A Kingston diz que zera quando desliga.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phy: Option<u64>,
    /// Vezes em que ficou sem energia sem ninguém avisar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cuts: Option<u64>,
    /// Vezes que ligou.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starts: Option<u64>,
    /// Quanto resta da vida do SSD, de 0 a 100.
    #[serde(skip)]
    pub life: Option<u64>,
    #[serde(skip)]
    pub hours: Option<u64>,
    /// O NVMe diz que não aguenta mais.
    #[serde(skip)]
    pub dying: bool,
}

/// Uma linha das trinta: o número dela, o valor de 0 a 100, e os seis bytes.
struct Line {
    id: u8,
    value: u8,
    raw: [u8; 6],
}

impl Line {
    fn low(&self, bytes: usize) -> u64 {
        number(&self.raw[..bytes])
    }
}

fn number(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .rev()
        .fold(0, |sum, byte| sum << 8 | u64::from(*byte))
}

const LINES: usize = 30;

/// `None`: vazio, cortado ou repetido, que é de quem não responde ou responde torto.
fn lines(data: &[u8]) -> Option<Vec<Line>> {
    let all: Vec<_> = data
        .get(2..2 + LINES * 12)?
        .chunks_exact(12)
        .filter(|line| line[0] != 0)
        .map(|line| Line {
            id: line[0],
            value: line[3],
            raw: [line[5], line[6], line[7], line[8], line[9], line[10]],
        })
        .collect();
    let mut ids: Vec<_> = all.iter().map(|line| line.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (!all.is_empty() && ids.len() == all.len()).then_some(all)
}

enum Family {
    /// Os Kingston que seguem o documento MKP-521 dela, e o A400.
    Kingston,
    Crucial,
    Samsung,
    /// Os HD se entendem entre si nos números que interessam aqui.
    Hdd,
}

fn family(model: &str, kind: Kind) -> Option<Family> {
    let model = model.to_uppercase();
    let has = |names: &[&str]| names.iter().any(|name| model.contains(name));
    const KINGSTON: [&str; 8] = [
        "SA400",
        "SM2280S3G2",
        "SEDC400S37",
        "SKC310S3",
        "SHSS3",
        "SUV300S3",
        "SKC400S37",
        "SV310S3",
    ];
    if model.contains("KINGSTON") && has(&KINGSTON) {
        return Some(Family::Kingston);
    }
    let crucial = ["BX300SSD", "BX500SSD", "MX200SSD", "MX300SSD", "MX500SSD"];
    if (model.starts_with("CT") || model.starts_with("CRUCIAL_CT")) && has(&crucial) {
        return Some(Family::Crucial);
    }
    let samsung = ["SSD 840", "SSD 850", "SSD 860", "SSD 870"];
    if model.contains("SAMSUNG") && has(&samsung) {
        return Some(Family::Samsung);
    }
    (kind == Kind::Hdd).then_some(Family::Hdd)
}

/// Os 512 bytes de um disco SATA, como o Windows entrega.
pub fn ata(model: &str, firmware: &str, kind: Kind, data: &[u8]) -> Option<Smart> {
    let family = family(model, kind)?;
    let lines = lines(data)?;
    let line = |id: u8| lines.iter().find(|line| line.id == id);
    // Tudo em 255 é o disco dizendo que não conta.
    let count = |id: u8, bytes: usize| {
        line(id)
            .filter(|line| line.raw[..4] != [0xff; 4])
            .map(|line| line.low(bytes))
    };
    let common = Smart {
        uncorrected: count(187, 4),
        crc: count(199, 4),
        starts: count(12, 4),
        hours: count(9, 3).filter(|h| *h > 0),
        ..Smart::default()
    };
    Some(match family {
        Family::Kingston => Smart {
            // Os dois primeiros bytes são os de fábrica: todo SSD sai com alguns, e não são defeito.
            retired: line(170).map(|line| number(&line.raw[4..])),
            phy: count(168, 4),
            cuts: count(192, 4),
            life: line(231).and_then(|line| kingston_life(line, firmware)),
            ..common
        },
        Family::Crucial => Smart {
            retired: count(5, 4),
            cuts: count(174, 4),
            // O número conta o gasto, e o valor, o que resta: só vale se um confirma o outro.
            life: line(202).and_then(|line| {
                let left = 100_u64.saturating_sub(line.low(2));
                (left == u64::from(line.value)).then_some(left)
            }),
            ..common
        },
        Family::Samsung => Smart {
            retired: count(5, 2),
            cuts: count(235, 4),
            life: line(177)
                .map(|line| u64::from(line.value))
                .filter(|left| (1..=100).contains(left)),
            ..common
        },
        Family::Hdd => Smart {
            // Em alguns HD os bytes de cima são outra conta.
            retired: count(5, 2),
            pending: count(197, 2),
            uncorrected: count(187, 2),
            ..common
        },
    })
}

/// O que resta vem no primeiro byte. Num firmware ele fica zerado e quem conta é o valor: zero não dá
/// para saber se é novo ou acabado, e aí não se diz nada.
fn kingston_life(line: &Line, firmware: &str) -> Option<u64> {
    let left = if firmware.trim() == "03070009" {
        line.value
    } else {
        line.raw[0]
    };
    (1..=100).contains(&left).then_some(u64::from(left))
}

const LOG: usize = 512;
/// Onde começa o registro, na pergunta e na resposta: a descrição (8) e o pedido ao NVMe (40).
const LOG_AT: usize = 48;
/// O pedido, e o lugar da resposta.
pub const NVME_BYTES: usize = LOG_AT + LOG;

/// A pergunta que o Windows documenta para ler a saúde de um NVMe (`IOCTL_STORAGE_QUERY_PROPERTY`).
pub fn nvme_question() -> Vec<u8> {
    let words: [u32; 8] = [
        50, // StorageDeviceProtocolSpecificProperty
        0,  // PropertyStandardQuery
        3,  // ProtocolTypeNvme
        2,  // NVMeDataTypeLogPage
        2,  // NVME_LOG_PAGE_HEALTH_INFO
        0,
        (LOG_AT - 8) as u32,
        LOG as u32,
    ];
    let mut bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    bytes.resize(NVME_BYTES, 0);
    bytes
}

/// O que o Windows devolveu para `nvme_question`.
pub fn nvme(answer: &[u8]) -> Option<Smart> {
    let word = |at: usize| Some(number(answer.get(at..at + 4)?) as usize);
    let from = 8 + word(24)?;
    if word(8)? != 3 || word(12)? != 2 || word(28)? < LOG || from < LOG_AT {
        return None;
    }
    let log = answer.get(from..from.checked_add(LOG)?)?;
    // Disco de máquina virtual responde tudo zerado.
    if log.iter().all(|byte| *byte == 0) {
        return None;
    }
    // São 16 bytes, e a tela não sabe contar além disto.
    let count = |at: usize| {
        let big = log[at + 8..at + 16].iter().any(|byte| *byte != 0);
        Some(number(&log[at..at + 8])).filter(|n| !big && *n < 1 << 53)
    };
    Some(Smart {
        uncorrected: count(160),
        cuts: count(144),
        starts: count(112),
        hours: count(128).filter(|h| *h > 0),
        life: Some(100_u64.saturating_sub(u64::from(log[5]))),
        // Reserva no fim, confiança perdida, ou só leitura. Os outros avisos são de calor e de bateria.
        dying: log[0] & 0b1101 != 0,
        ..Smart::default()
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// Número, valor e os seis bytes de cada linha.
    pub(crate) fn sample(lines: &[(u8, u8, u64)]) -> Vec<u8> {
        let mut data = vec![0; 512];
        data[0] = 16;
        for (i, (id, value, raw)) in lines.iter().enumerate() {
            let at = 2 + i * 12;
            data[at] = *id;
            data[at + 3] = *value;
            data[at + 4] = *value;
            data[at + 5..at + 11].copy_from_slice(&raw.to_le_bytes()[..6]);
        }
        let sum = data.iter().fold(0_u8, |sum, byte| sum.wrapping_add(*byte));
        data[511] = sum.wrapping_neg();
        data
    }

    /// Visto num posto: parece bom, e o sinal com a placa tropeça.
    pub(crate) fn a400() -> Vec<u8> {
        sample(&[
            (1, 100, 0x64),
            (9, 100, 23_532),
            (12, 100, 0x23e),
            (168, 100, 0x91),
            (170, 100, 0),
            (187, 100, 0),
            (192, 100, 0x1e6),
            (196, 100, 0),
            (199, 100, 0),
            (231, 82, 82),
        ])
    }

    fn told(smart: Option<Smart>) -> serde_json::Value {
        json!(smart.expect("não leu"))
    }

    #[test]
    fn o_kingston_que_parecia_gasto() {
        let found = ata("KINGSTON SA400S37240G", "SAI20103", Kind::Ssd, &a400()).unwrap();
        assert_eq!((found.life, found.hours), (Some(82), Some(23_532)));
        assert_eq!(
            told(Some(found)),
            json!({"retired": 0, "uncorrected": 0, "crc": 0, "phy": 145, "cuts": 486, "starts": 574})
        );
    }

    #[test]
    fn bloco_ruim_de_fabrica_nao_e_defeito() {
        let of = |raw| {
            ata(
                "KINGSTON SA400S37240G",
                "SBFKB1D2",
                Kind::Ssd,
                &sample(&[(170, 100, raw)]),
            )
        };
        assert_eq!(of(7).unwrap().retired, Some(0));
        assert_eq!(of(3 << 32 | 7).unwrap().retired, Some(3));
    }

    #[test]
    fn vida_que_cada_firmware_conta_de_um_jeito() {
        let of = |firmware, value, raw| {
            let data = sample(&[(231, value, raw)]);
            ata("KINGSTON SA400S37120G", firmware, Kind::Ssd, &data)
                .unwrap()
                .life
        };
        assert_eq!(of("SBFKB1D2", 1, 99), Some(99));
        assert_eq!(of("03070009", 99, 0), Some(99));
        assert_eq!(of("NOVO", 100, 0), None, "não se inventa disco acabado");
        assert_eq!(of("NOVO", 100, 200), None);
    }

    #[test]
    fn hd_com_setor_trocado_e_setor_que_nao_le() {
        // Nos bytes de cima do 5 há outra conta.
        let data = sample(&[
            (5, 98, 9 << 16 | 24),
            (9, 50, 7 << 32 | 41_000),
            (197, 100, 3),
            (199, 200, 12),
        ]);
        let found = ata("ST500DM002-1BD142", "KC48", Kind::Hdd, &data).unwrap();
        assert_eq!((found.hours, found.life), (Some(41_000), None));
        assert_eq!(
            told(Some(found)),
            json!({"retired": 24, "pending": 3, "crc": 12})
        );
        let silent = sample(&[(5, 100, 0xffff_ffff), (199, 200, 0)]);
        assert_eq!(told(ata("WDC", "1", Kind::Hdd, &silent)), json!({"crc": 0}));
    }

    #[test]
    fn crucial_e_samsung_no_vocabulario_deles() {
        let crucial = sample(&[(5, 100, 2), (12, 100, 90), (174, 100, 40), (202, 88, 12)]);
        let found = ata("CT240BX500SSD1", "M6CR013", Kind::Ssd, &crucial).unwrap();
        assert_eq!(found.life, Some(88));
        assert_eq!(
            told(Some(found)),
            json!({"retired": 2, "cuts": 40, "starts": 90})
        );
        let odd = sample(&[(202, 88, 50)]);
        assert_eq!(
            ata("CT240BX500SSD1", "x", Kind::Ssd, &odd).unwrap().life,
            None
        );
        let samsung = sample(&[(5, 100, 0), (177, 93, 120), (199, 99, 4), (235, 99, 31)]);
        let found = ata("Samsung SSD 860 EVO 250GB", "RVT01B6Q", Kind::Ssd, &samsung).unwrap();
        assert_eq!(found.life, Some(93));
        assert_eq!(
            told(Some(found)),
            json!({"retired": 0, "crc": 4, "cuts": 31})
        );
    }

    #[test]
    fn modelo_desconhecido_ou_disco_calado_e_nao_sei() {
        assert_eq!(ata("SSD SEM MARCA 240GB", "1", Kind::Ssd, &a400()), None);
        for data in [
            vec![],
            vec![0; 512],
            vec![0xff; 512],
            a400()[..200].to_vec(),
        ] {
            assert_eq!(
                ata("KINGSTON SA400S37240G", "SAI20103", Kind::Ssd, &data),
                None
            );
        }
    }

    pub(crate) fn nvme_log(warning: u8, used: u8, counts: &[(usize, u64)]) -> Vec<u8> {
        let mut answer = nvme_question();
        // No lugar da pergunta vem a versão e o tamanho.
        answer[..8].copy_from_slice(&[48, 0, 0, 0, 48, 0, 0, 0]);
        let log = &mut answer[LOG_AT..];
        (log[0], log[3], log[4], log[5]) = (warning, 100, 10, used);
        for (at, n) in counts {
            log[*at..*at + 8].copy_from_slice(&n.to_le_bytes());
        }
        answer
    }

    #[test]
    fn nvme_conta_no_registro_dele() {
        let log = nvme_log(0, 7, &[(112, 310), (128, 9_000), (144, 25), (160, 0)]);
        let found = nvme(&log).unwrap();
        assert_eq!(
            (found.life, found.hours, found.dying),
            (Some(93), Some(9_000), false)
        );
        assert_eq!(
            told(Some(found)),
            json!({"uncorrected": 0, "cuts": 25, "starts": 310})
        );
        assert!(nvme(&nvme_log(0b100, 7, &[])).unwrap().dying);
        assert!(!nvme(&nvme_log(0b10, 7, &[])).unwrap().dying, "só calor");
        assert_eq!(nvme(&nvme_log(0, 130, &[])).unwrap().life, Some(0));
    }

    #[test]
    fn nvme_que_nao_responde() {
        assert_eq!(nvme(&[]), None);
        assert_eq!(nvme(&nvme_question()), None, "tudo zerado");
        assert_eq!(nvme(&nvme_log(0, 7, &[])[..300]), None);
        let mut far = nvme_log(0, 7, &[]);
        far[24..28].copy_from_slice(&[0xff; 4]);
        assert_eq!(nvme(&far), None);
    }

    #[test]
    fn a_pergunta_e_a_que_o_windows_documenta() {
        let question = nvme_question();
        assert_eq!(question.len(), 560);
        assert_eq!(question[..4], 50_u32.to_le_bytes());
        assert_eq!(question[24..32], [40, 0, 0, 0, 0, 2, 0, 0]);
    }
}
