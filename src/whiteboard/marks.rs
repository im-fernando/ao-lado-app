//! Ao Lado: as marcas de quem está desenhando, na janela transparente do RustDesk.
//! A regra e o traço moram em `ao_lado::marks`.

use super::CustomEvent;
use ao_lado::marks::{paint::Painter, Board, Command};
use hbb_common::log;
use std::{
    collections::HashMap,
    sync::mpsc,
    time::{Duration, Instant},
};
use tiny_skia::PixmapMut;

/// O lápis de uma conexão. Abre a janela no primeiro uso, e largá-lo apaga tudo o que desenhou.
///
/// Tem linha própria porque abrir a janela leva até alguns segundos, e a conexão não pode parar de
/// mandar imagem enquanto isso.
pub struct Pencil(mpsc::Sender<Command>);

impl Pencil {
    pub fn new(connection: i32, person: String) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || hold(format!("{connection}-marks"), person, rx));
        Self(tx)
    }

    pub fn draw(&self, command: Command) {
        self.0.send(command).ok();
    }
}

fn hold(key: String, person: String, commands: mpsc::Receiver<Command>) {
    super::register_whiteboard(key.clone());
    let started = Instant::now();
    while !super::is_whiteboard_ready() {
        if started.elapsed() > Duration::from_secs(10) {
            log::error!("Ao Lado: a janela de desenho não abriu");
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    super::update_whiteboard(key.clone(), CustomEvent::Person(person));
    for command in commands {
        super::update_whiteboard(key.clone(), CustomEvent::Marks(command));
    }
    super::unregister_whiteboard(key);
}

/// Se dá para mostrar marcas neste computador.
pub fn is_supported() -> bool {
    #[cfg(target_os = "windows")]
    return crate::platform::windows::is_win_10_or_greater();
    #[cfg(target_os = "linux")]
    return super::is_supported() && super::linux::sees_through();
}

/// O lado de dentro da janela.
pub(super) struct Layer {
    painter: Painter,
    boards: HashMap<String, (String, Board)>,
    origin: (f32, f32),
    monitor: (f32, f32, f32),
}

impl Layer {
    pub fn new() -> Self {
        let displays = crate::server::display_service::try_get_displays().unwrap_or_default();
        let origins: Vec<_> = displays
            .iter()
            .map(|d| (d.origin().0 as f32, d.origin().1 as f32, d.width() as f32))
            .collect();
        let origin = origins
            .iter()
            .fold(None, |min: Option<(f32, f32)>, (x, y, _)| {
                Some(min.map_or((*x, *y), |m| (m.0.min(*x), m.1.min(*y))))
            })
            .unwrap_or_default();
        // O principal é o que começa em zero.
        let main = origins
            .iter()
            .find(|(x, y, _)| *x == 0.0 && *y == 0.0)
            .or(origins.first())
            .copied()
            .unwrap_or_default();
        Self {
            painter: Painter::new(true),
            boards: HashMap::new(),
            origin,
            monitor: (main.0 - origin.0, main.1 - origin.1, main.2),
        }
    }

    pub fn person(&mut self, key: String, name: String) {
        self.boards.entry(key).or_default().0 = name;
    }

    pub fn apply(&mut self, key: String, command: Command) {
        self.boards
            .entry(key)
            .or_default()
            .1
            .apply(command, Instant::now());
    }

    pub fn forget(&mut self, key: &str) {
        self.boards.remove(key);
    }

    pub fn draw(&mut self, pixmap: &mut PixmapMut) {
        let now = Instant::now();
        for (_, board) in self.boards.values_mut() {
            board.expire(now);
            self.painter.board(pixmap, board, self.origin, now);
        }
        let mut drawing = self.boards.values().filter(|(_, b)| b.is_drawing());
        if let Some((name, _)) = drawing.next() {
            let name = if name.is_empty() { "Alguém" } else { name };
            let text = format!("{name} está desenhando na sua tela");
            self.painter.banner(pixmap, &text, self.monitor);
        }
    }

    /// Quando desenhar de novo sem ordem nova: só enquanto uma marca some.
    pub fn next_frame(&self) -> Option<Duration> {
        let now = Instant::now();
        self.boards
            .values()
            .filter_map(|(_, b)| b.next_change(now))
            .min()
            .map(|wait| wait.max(super::server::FRAME))
    }
}
