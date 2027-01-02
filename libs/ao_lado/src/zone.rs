//! O fuso e a hora se decidem juntos. Quem deixou o Windows em outro fuso e acertou o ponteiro à
//! mão tem a hora da parede certa e a de Greenwich errada: acertar só a hora estragaria a parede.

use crate::clock::AGAIN;
use serde::Deserialize;
use std::time::Instant;

/// Quem acerta o ponteiro à mão não acerta o segundo.
const BY_HAND: i64 = 5 * 60_000;
const HOUR: i64 = 60 * 60_000;
/// Mais longe que isto é data errada, e não fuso.
const FAR: i64 = 6;

/// O fuso do posto, como a API sabe. Em minutos.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Expected {
    /// Vazio: há sinal de mais de um fuso.
    pub offset: Option<i32>,
    /// Alguém disse. Sem isto é só o mais provável.
    #[serde(default)]
    pub sure: bool,
}

/// O que se sabe aqui, neste computador.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Known {
    /// O fuso que alguém escolheu no Preparar.
    pub chosen: Option<i32>,
    /// Alguém voltou o fuso depois de nós: não se insiste.
    pub left: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    Right,
    /// O certo é este.
    Wrong(i32),
    Doubt,
}

/// O erro da hora quando é de horas cheias, em minutos: é a marca de quem compensou o fuso à mão.
pub fn whole_hours(ahead: i64) -> Option<i32> {
    let hours = (ahead.abs() + HOUR / 2) / HOUR * ahead.signum();
    (hours != 0 && hours.abs() <= FAR && (ahead - hours * HOUR).abs() <= BY_HAND)
        .then_some(hours as i32 * 60)
}

/// `offset` é o de agora, e não o nome: o Windows antigo ainda põe horário de verão no fuso certo.
/// `noronha` diz se o -02:00 daqui é o da ilha.
pub fn judge(expected: Expected, known: Known, offset: i32, ahead: i64, noronha: bool) -> Verdict {
    let (target, sure) = match known.chosen {
        Some(chosen) => (Some(chosen), true),
        None => (expected.offset, expected.sure),
    };
    // O fuso que a hora da parede mostra.
    let wall = whole_hours(ahead).map(|minutes| offset + minutes);
    let brazilian = matches!(offset, -180 | -240 | -300) || (offset == -120 && noronha);
    match target {
        Some(right) if right == offset => {
            if !sure && matches!(wall, Some(-240 | -300)) {
                Verdict::Doubt
            } else {
                Verdict::Right
            }
        }
        _ if known.left => match wall {
            Some(_) => Verdict::Doubt,
            None => Verdict::Right,
        },
        Some(right) if sure || !brazilian || wall == Some(right) => Verdict::Wrong(right),
        None if brazilian && wall.is_none() => Verdict::Right,
        _ => Verdict::Doubt,
    }
}

/// Como está a hora daqui. A API avisa quem cuida do posto quando não é `Right`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hour {
    Right,
    Doubt,
    /// O Windows não deixou mudar o fuso.
    Zone,
    /// Nem a hora.
    Clock,
    /// Nem ligar a hora automática.
    Automatic,
}

impl Hour {
    pub fn name(self) -> &'static str {
        match self {
            Hour::Right => "right",
            Hour::Doubt => "doubt",
            Hour::Zone => "zone",
            Hour::Clock => "clock",
            Hour::Automatic => "automatic",
        }
    }
}

/// Uma tentativa que falhou espera uma hora.
#[derive(Debug, Default)]
pub struct Attempt {
    at: Option<Instant>,
    pub failed: bool,
}

impl Attempt {
    pub fn may(&self, now: Instant) -> bool {
        self.at.map_or(true, |at| now.duration_since(at) >= AGAIN)
    }
    pub fn tried(&mut self, ok: bool, now: Instant) {
        self.at = Some(now);
        self.failed = !ok;
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUESS: Expected = Expected {
        offset: Some(-180),
        sure: false,
    };
    const NOBODY: Known = Known {
        chosen: None,
        left: false,
    };
    const H: i64 = HOUR;

    #[test]
    fn so_erro_de_hora_cheia_e_marca_de_fuso() {
        assert_eq!(whole_hours(H), Some(60));
        assert_eq!(whole_hours(-H - 2 * 60_000), Some(-60));
        assert_eq!(whole_hours(5 * H - 60_000), Some(300));
        for other in [0, 20_000, 30 * 60_000, H + 6 * 60_000, 24 * H, -24 * H] {
            assert_eq!(whole_hours(other), None, "{other}");
        }
    }

    #[test]
    fn sem_ninguem_ter_dito_so_muda_com_prova() {
        use Verdict::*;
        for (offset, ahead, noronha, verdict) in [
            (-180, 0, false, Right),
            // Certo para quem olha a parede, e uma hora errado por dentro.
            (-240, H, false, Wrong(-180)),
            (-300, 2 * H, false, Wrong(-180)),
            // Pode ser um posto de Cuiabá.
            (-240, 0, false, Doubt),
            (-300, 0, false, Doubt),
            // O mesmo ao contrário: a parede mostra a hora de Cuiabá.
            (-180, -H, false, Doubt),
            (-180, H, false, Right),
            (-180, -120_000, false, Right),
            // Horário de verão de Windows velho, com o ponteiro certo ou não.
            (-120, 0, false, Wrong(-180)),
            (-120, -H, false, Wrong(-180)),
            (-120, 0, true, Doubt),
            // Windows recém-instalado.
            (-480, 0, false, Wrong(-180)),
            (0, 0, false, Wrong(-180)),
        ] {
            assert_eq!(
                judge(GUESS, NOBODY, offset, ahead, noronha),
                verdict,
                "{offset} {ahead}"
            );
        }
    }

    #[test]
    fn com_alguem_dizendo_vale_o_que_disse() {
        let manaus = Expected {
            offset: Some(-240),
            sure: true,
        };
        assert_eq!(judge(manaus, NOBODY, -240, 0, false), Verdict::Right);
        assert_eq!(judge(manaus, NOBODY, -180, 0, false), Verdict::Wrong(-240));
        // O que escolheram neste computador vence o do resto do posto.
        let here = Known {
            chosen: Some(-180),
            left: false,
        };
        assert_eq!(judge(manaus, here, -180, -H, false), Verdict::Right);
        assert_eq!(judge(manaus, here, -240, 0, false), Verdict::Wrong(-180));
    }

    #[test]
    fn na_duvida_so_avisa_quando_algo_nao_bate() {
        let doubt = Expected {
            offset: None,
            sure: false,
        };
        for (offset, ahead, verdict) in [
            (-180, 0, Verdict::Right),
            (-240, 0, Verdict::Right),
            (-240, H, Verdict::Doubt),
            (-480, 0, Verdict::Doubt),
            (-120, 0, Verdict::Doubt),
        ] {
            assert_eq!(judge(doubt, NOBODY, offset, ahead, false), verdict);
        }
    }

    #[test]
    fn com_quem_voltou_nao_se_briga() {
        let sure = Expected {
            offset: Some(-180),
            sure: true,
        };
        let left = Known {
            chosen: None,
            left: true,
        };
        assert_eq!(judge(sure, left, -240, 0, false), Verdict::Right);
        // Mas acertar a hora por cima estragaria a parede: pergunta.
        assert_eq!(judge(sure, left, -240, H, false), Verdict::Doubt);
    }
}
