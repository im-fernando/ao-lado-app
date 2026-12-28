//! O que uma pessoa desenha na tela da outra: as ordens que chegam e as marcas que ficam.
//!
//! Quem desenha já passou pelo passe, mas o que ela manda continua sendo entrada de fora: tudo
//! aqui tem teto.

#[cfg(feature = "paint")]
pub mod paint;

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// O canal, dentro das mensagens que o RustDesk já sabe transportar.
pub const CHANNEL: &str = "ao-lado/marks";
/// Como o computador de lá diz que sabe mostrar marcas.
pub const SUPPORT: &str = "ao_lado_marks";

pub const FADE_AFTER: Duration = Duration::from_secs(5);
pub const FADE_FOR: Duration = Duration::from_millis(500);

const MAX_MESSAGE: usize = 64 * 1024;
const MAX_MARKS: usize = 300;
const MAX_POINTS: usize = 4_000;
const MAX_TEXT: usize = 200;
const MAX_COORDINATE: f32 = 100_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tool {
    Pen,
    Arrow,
    Box,
    Circle,
    Highlight,
    Number,
    Text,
    Cover,
}

impl Tool {
    /// As formas de dois pontos guardam só onde começou e onde está.
    fn two_points(self) -> bool {
        matches!(self, Self::Arrow | Self::Box | Self::Circle | Self::Cover)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ink {
    Yellow,
    Coral,
    White,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Command {
    /// Entrou no modo de desenho: a janela de lá precisa abrir antes do primeiro traço.
    Start,
    /// Marca nova, ou a mesma forma num tamanho novo.
    Put(Mark),
    /// Mais um pedaço do traço da caneta.
    More {
        id: u32,
        points: Vec<(f32, f32)>,
    },
    /// Soltou o botão. O prazo de sumir conta daqui.
    Done {
        id: u32,
    },
    Remove {
        id: u32,
    },
    Clear,
    /// Voltou para o mouse. As marcas que não somem ficam.
    Stop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub id: u32,
    pub tool: Tool,
    pub ink: Ink,
    pub width: f32,
    pub points: Vec<(f32, f32)>,
    #[serde(default)]
    pub text: String,
    /// Some sozinha.
    #[serde(default)]
    pub fades: bool,
}

fn inside(points: &[(f32, f32)]) -> bool {
    points.iter().all(|(x, y)| {
        x.is_finite() && y.is_finite() && x.abs() <= MAX_COORDINATE && y.abs() <= MAX_COORDINATE
    })
}

/// `None` para o que não for uma ordem inteira e dentro dos tetos.
pub fn decode(bytes: &[u8]) -> Option<Command> {
    if bytes.len() > MAX_MESSAGE {
        return None;
    }
    let command: Command = serde_json::from_slice(bytes).ok()?;
    let valid = match &command {
        Command::Put(m) => {
            !m.points.is_empty()
                && m.points.len() <= MAX_POINTS
                && inside(&m.points)
                && m.width.is_finite()
                && (1.0..=200.0).contains(&m.width)
                && m.text.chars().count() <= MAX_TEXT
                && !m.text.chars().any(char::is_control)
        }
        Command::More { points, .. } => points.len() <= MAX_POINTS && inside(points),
        _ => true,
    };
    valid.then_some(command)
}

#[derive(Debug)]
struct Placed {
    mark: Mark,
    done: Option<Instant>,
}

/// As marcas de uma pessoa.
#[derive(Debug, Default)]
pub struct Board {
    marks: Vec<Placed>,
    drawing: bool,
}

impl Board {
    pub fn apply(&mut self, command: Command, now: Instant) {
        match command {
            Command::Start => self.drawing = true,
            Command::Stop => {
                self.drawing = false;
                // Quem saiu no meio de um traço não manda mais o fim dele.
                for p in &mut self.marks {
                    p.done.get_or_insert(now);
                }
            }
            Command::Put(mark) => {
                if let Some(p) = self.find(mark.id) {
                    p.mark = mark;
                    return;
                }
                if self.marks.len() >= MAX_MARKS {
                    self.marks.remove(0);
                }
                self.marks.push(Placed { mark, done: None });
            }
            Command::More { id, points } => {
                if let Some(p) = self.find(id) {
                    if !p.mark.tool.two_points() {
                        let room = MAX_POINTS.saturating_sub(p.mark.points.len());
                        p.mark.points.extend(points.into_iter().take(room));
                    }
                }
            }
            Command::Done { id } => {
                if let Some(p) = self.find(id) {
                    p.done = Some(now);
                }
            }
            Command::Remove { id } => self.marks.retain(|p| p.mark.id != id),
            Command::Clear => self.marks.clear(),
        }
    }

    fn find(&mut self, id: u32) -> Option<&mut Placed> {
        self.marks.iter_mut().find(|p| p.mark.id == id)
    }

    pub fn is_drawing(&self) -> bool {
        self.drawing
    }

    /// Tira o que já sumiu. `true` quando tirou alguma.
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.marks.len();
        self.marks.retain(|p| p.opacity(now) > 0.0);
        self.marks.len() != before
    }

    /// Quando a imagem muda sozinha de novo. `None`: só com ordem nova.
    pub fn next_change(&self, now: Instant) -> Option<Duration> {
        self.marks
            .iter()
            .filter(|p| p.mark.fades)
            .filter_map(|p| p.done)
            .map(|done| (done + FADE_AFTER).saturating_duration_since(now))
            .min()
    }

    /// Cada marca com a sua opacidade, da mais antiga para a mais nova.
    pub fn visible(&self, now: Instant) -> impl Iterator<Item = (&Mark, f32)> {
        self.marks
            .iter()
            .map(move |p| (&p.mark, p.opacity(now)))
            .filter(|(_, opacity)| *opacity > 0.0)
    }
}

impl Placed {
    fn opacity(&self, now: Instant) -> f32 {
        let Some(done) = self.done.filter(|_| self.mark.fades) else {
            return 1.0;
        };
        let fading = now
            .saturating_duration_since(done)
            .saturating_sub(FADE_AFTER);
        (1.0 - fading.as_secs_f32() / FADE_FOR.as_secs_f32()).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(id: u32, tool: Tool, fades: bool) -> Mark {
        Mark {
            id,
            tool,
            ink: Ink::Yellow,
            width: 4.0,
            points: vec![(10.0, 10.0), (50.0, 40.0)],
            text: String::new(),
            fades,
        }
    }

    fn ids(board: &Board, now: Instant) -> Vec<u32> {
        board.visible(now).map(|(m, _)| m.id).collect()
    }

    /// O que a tela (Dart) manda. O mesmo texto é conferido em `flutter/test/ao_lado/marks_test.dart`.
    #[test]
    fn reads_what_the_screen_sends() {
        let sent = include_str!("../fixtures/marks.jsonl");
        let read: Vec<_> = sent.lines().map(|l| decode(l.as_bytes())).collect();
        assert!(read.iter().all(Option::is_some), "{read:?}");
        assert_eq!(read[0], Some(Command::Start));
        assert_eq!(
            read[1],
            Some(Command::Put(Mark {
                id: 1,
                tool: Tool::Pen,
                ink: Ink::Yellow,
                width: 4.0,
                points: vec![(10.0, 20.0)],
                text: String::new(),
                fades: true,
            }))
        );
        assert_eq!(read.last(), Some(&Some(Command::Stop)));
    }

    #[test]
    fn refuses_what_does_not_fit() {
        for bad in [
            r#"{"op":"put","id":1,"tool":"pen","ink":"yellow","width":4,"points":[]}"#,
            r#"{"op":"put","id":1,"tool":"pen","ink":"yellow","width":0,"points":[[1,1]]}"#,
            r#"{"op":"put","id":1,"tool":"pen","ink":"yellow","width":4,"points":[[1e30,1]]}"#,
            r#"{"op":"put","id":1,"tool":"laser","ink":"yellow","width":4,"points":[[1,1]]}"#,
            r#"{"op":"put","id":1,"tool":"text","ink":"white","width":4,"points":[[1,1]],"text":"a\nb"}"#,
            r#"{"op":"format-disk"}"#,
            "",
        ] {
            assert_eq!(decode(bad.as_bytes()), None, "{bad}");
        }
        let long = format!(
            r#"{{"op":"put","id":1,"tool":"text","ink":"white","width":4,"points":[[1,1]],"text":"{}"}}"#,
            "a".repeat(MAX_TEXT + 1)
        );
        assert_eq!(decode(long.as_bytes()), None);
        assert_eq!(decode(&vec![b' '; MAX_MESSAGE + 1]), None);
    }

    #[test]
    fn fades_five_seconds_after_letting_go() {
        let t = Instant::now();
        let mut board = Board::default();
        board.apply(Command::Put(mark(1, Tool::Box, true)), t);
        board.apply(Command::Put(mark(2, Tool::Box, false)), t);
        let held = t + Duration::from_secs(60);
        assert_eq!(ids(&board, held), [1, 2], "ainda segurando o botão");
        assert_eq!(board.next_change(held), None);

        board.apply(Command::Done { id: 1 }, held);
        board.apply(Command::Done { id: 2 }, held);
        assert_eq!(board.next_change(held), Some(FADE_AFTER));
        let half = held + FADE_AFTER + FADE_FOR / 2;
        let opacity: Vec<_> = board.visible(half).map(|(_, o)| o).collect();
        assert!((opacity[0] - 0.5).abs() < 0.01 && opacity[1] == 1.0);

        let gone = held + FADE_AFTER + FADE_FOR;
        assert!(board.expire(gone));
        assert_eq!(ids(&board, gone), [2]);
        assert_eq!(board.next_change(gone), None);
    }

    #[test]
    fn leaving_mid_stroke_does_not_leave_a_mark_forever() {
        let t = Instant::now();
        let mut board = Board::default();
        board.apply(Command::Start, t);
        board.apply(Command::Put(mark(1, Tool::Pen, true)), t);
        board.apply(Command::Stop, t);
        assert!(!board.is_drawing());
        assert!(board.expire(t + FADE_AFTER + FADE_FOR));
    }

    #[test]
    fn grows_the_pen_and_replaces_the_shape() {
        let t = Instant::now();
        let mut board = Board::default();
        board.apply(Command::Put(mark(1, Tool::Pen, false)), t);
        let more = |id| Command::More {
            id,
            points: vec![(60.0, 60.0)],
        };
        board.apply(more(1), t);
        board.apply(more(99), t);
        board.apply(Command::Put(mark(2, Tool::Arrow, false)), t);
        board.apply(more(2), t);
        let sizes: Vec<_> = board.visible(t).map(|(m, _)| m.points.len()).collect();
        assert_eq!(sizes, [3, 2]);

        let mut wider = mark(2, Tool::Arrow, false);
        wider.points[1] = (90.0, 90.0);
        board.apply(Command::Put(wider.clone()), t);
        assert_eq!(board.visible(t).nth(1).map(|(m, _)| m), Some(&wider));

        board.apply(Command::Remove { id: 1 }, t);
        assert_eq!(ids(&board, t), [2]);
        board.apply(Command::Clear, t);
        assert!(ids(&board, t).is_empty());
    }

    #[test]
    fn has_a_ceiling() {
        let t = Instant::now();
        let mut board = Board::default();
        for id in 0..(MAX_MARKS as u32 + 10) {
            board.apply(Command::Put(mark(id, Tool::Pen, false)), t);
        }
        assert_eq!(ids(&board, t).len(), MAX_MARKS);
        assert_eq!(ids(&board, t)[0], 10, "sai a mais antiga");
        for _ in 0..3 {
            board.apply(
                Command::More {
                    id: 10,
                    points: vec![(1.0, 1.0); MAX_POINTS - 1],
                },
                t,
            );
        }
        let (first, _) = board.visible(t).next().unwrap();
        assert_eq!(first.points.len(), MAX_POINTS);
    }
}
