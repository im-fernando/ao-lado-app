//! O traço. A tela de quem desenha tem o mesmo desenho em `flutter/lib/ao_lado/marks_view.dart`:
//! mudou aqui, muda lá, senão a pessoa vê uma coisa e quem está lá vê outra.

use super::{Board, Ink, Mark, Tool};
use std::time::Instant;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, PixmapMut, Rect, Stroke,
    Transform,
};
use ttf_parser::{Face, OutlineBuilder};

static FONT: &[u8] = include_bytes!("../../fonts/AtkinsonHyperlegibleNext-Bold.ttf");

const DARK: (u8, u8, u8) = (0x3A, 0x2A, 0x06);
const COVER: (u8, u8, u8) = (0x13, 0x20, 0x1D);

fn rgb(ink: Ink) -> (u8, u8, u8) {
    match ink {
        Ink::Yellow => (0xF5, 0xB5, 0x2E),
        Ink::Coral => (0xFF, 0x9C, 0x92),
        Ink::White => (0xFF, 0xFF, 0xFF),
    }
}

pub struct Painter {
    face: Option<Face<'static>>,
    /// A janela do sistema guarda azul primeiro.
    bgr: bool,
}

impl Painter {
    pub fn new(bgr: bool) -> Self {
        Self {
            face: Face::parse(FONT, 0).ok(),
            bgr,
        }
    }

    /// `origin`: onde a janela começa na área de trabalho. As marcas chegam em posição de tela.
    pub fn board(&self, pixmap: &mut PixmapMut, board: &Board, origin: (f32, f32), now: Instant) {
        let at = Transform::from_translate(-origin.0, -origin.1);
        for (mark, opacity) in board.visible(now) {
            self.mark(pixmap, mark, opacity, at);
        }
    }

    /// O aviso de quem está desenhando, no alto do monitor (`left`, `top`, largura).
    pub fn banner(&self, pixmap: &mut PixmapMut, text: &str, monitor: (f32, f32, f32)) {
        let size = 18.0;
        let (path, width) = self.text(text, size);
        let (left, top, monitor_width) = monitor;
        let (w, h) = (width + 36.0, 36.0);
        let x = left + (monitor_width - w) / 2.0;
        if let Some(plate) = plate(x, top - 10.0, w, h + 10.0, 10.0) {
            self.fill(pixmap, &plate, rgb(Ink::Yellow), 1.0, Transform::identity());
        }
        if let Some(path) = path {
            let at = Transform::from_translate(x + 18.0, top + h / 2.0 + size * 0.34);
            self.fill(pixmap, &path, DARK, 1.0, at);
        }
    }

    fn mark(&self, pixmap: &mut PixmapMut, mark: &Mark, opacity: f32, at: Transform) {
        let color = rgb(mark.ink);
        let w = mark.width;
        let first = mark.points[0];
        let last = *mark.points.last().unwrap_or(&first);
        match mark.tool {
            Tool::Pen => self.outlined(pixmap, line(&mark.points), color, w, opacity, at),
            Tool::Highlight => {
                if let Some(path) = line(&mark.points) {
                    self.stroke(pixmap, &path, color, w * 5.0, opacity * 0.4, at);
                }
            }
            Tool::Arrow => self.outlined(pixmap, arrow(first, last, w), color, w, opacity, at),
            Tool::Box => {
                let path = rect(first, last)
                    .and_then(|r| plate(r.x(), r.y(), r.width(), r.height(), w * 1.5));
                self.outlined(pixmap, path, color, w, opacity, at);
            }
            Tool::Circle => {
                let path = rect(first, last).and_then(PathBuilder::from_oval);
                self.outlined(pixmap, path, color, w, opacity, at);
            }
            Tool::Cover => {
                if let Some(r) = rect(first, last) {
                    self.fill(pixmap, &PathBuilder::from_rect(r), COVER, opacity, at);
                }
            }
            Tool::Number => {
                let radius = w * 3.5;
                let size = radius * 1.2;
                if let Some(disc) = PathBuilder::from_circle(first.0, first.1, radius) {
                    self.fill(pixmap, &disc, color, opacity, at);
                    self.stroke(pixmap, &disc, DARK, w * 0.4, opacity, at);
                }
                let (path, width) = self.text(&mark.text, size);
                if let Some(path) = path {
                    let at = at.pre_translate(first.0 - width / 2.0, first.1 + size * 0.34);
                    self.fill(pixmap, &path, DARK, opacity, at);
                }
            }
            Tool::Text => {
                let size = w * 5.0;
                let (path, width) = self.text(&mark.text, size);
                let pad = size * 0.35;
                let plate = plate(
                    first.0,
                    first.1,
                    width + pad * 2.0,
                    size + pad * 2.0,
                    size * 0.3,
                );
                if let Some(plate) = plate {
                    self.fill(pixmap, &plate, color, opacity, at);
                    self.stroke(pixmap, &plate, DARK, w * 0.4, opacity, at);
                }
                if let Some(path) = path {
                    let at = at.pre_translate(first.0 + pad, first.1 + pad + size * 0.84);
                    self.fill(pixmap, &path, DARK, opacity, at);
                }
            }
        }
    }

    /// Traço claro com contorno escuro: aparece em cima de qualquer cor.
    fn outlined(
        &self,
        pixmap: &mut PixmapMut,
        path: Option<Path>,
        color: (u8, u8, u8),
        width: f32,
        opacity: f32,
        at: Transform,
    ) {
        if let Some(path) = path {
            self.stroke(pixmap, &path, DARK, width * 1.6, opacity, at);
            self.stroke(pixmap, &path, color, width, opacity, at);
        }
    }

    fn paint(&self, (r, g, b): (u8, u8, u8), opacity: f32) -> Paint<'static> {
        let (r, b) = if self.bgr { (b, r) } else { (r, b) };
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(r, g, b, (opacity * 255.0) as u8));
        paint.anti_alias = true;
        paint
    }

    fn fill(
        &self,
        pixmap: &mut PixmapMut,
        path: &Path,
        color: (u8, u8, u8),
        opacity: f32,
        at: Transform,
    ) {
        pixmap.fill_path(
            path,
            &self.paint(color, opacity),
            FillRule::Winding,
            at,
            None,
        );
    }

    fn stroke(
        &self,
        pixmap: &mut PixmapMut,
        path: &Path,
        color: (u8, u8, u8),
        width: f32,
        opacity: f32,
        at: Transform,
    ) {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pixmap.stroke_path(path, &self.paint(color, opacity), &stroke, at, None);
    }

    /// O texto em linhas, com a base em (0, 0), e a largura dele.
    fn text(&self, text: &str, size: f32) -> (Option<Path>, f32) {
        let Some(face) = &self.face else {
            return (None, 0.0);
        };
        let mut glyphs = Glyphs {
            path: PathBuilder::new(),
            scale: size / face.units_per_em() as f32,
            x: 0.0,
        };
        for c in text.chars() {
            let glyph = face.glyph_index(c).unwrap_or_default();
            face.outline_glyph(glyph, &mut glyphs);
            glyphs.x += face.glyph_hor_advance(glyph).unwrap_or(0) as f32 * glyphs.scale;
        }
        let width = glyphs.x;
        (glyphs.path.finish(), width)
    }
}

struct Glyphs {
    path: PathBuilder,
    scale: f32,
    x: f32,
}

impl Glyphs {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.scale, -y * self.scale)
    }
}

impl OutlineBuilder for Glyphs {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.at(x, y);
        self.path.move_to(p.0, p.1);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.at(x, y);
        self.path.line_to(p.0, p.1);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, p) = (self.at(x1, y1), self.at(x, y));
        self.path.quad_to(a.0, a.1, p.0, p.1);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, p) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.path.cubic_to(a.0, a.1, b.0, b.1, p.0, p.1);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

/// Um toque sem arrastar vira um ponto: linha de comprimento zero não aparece.
fn line(points: &[(f32, f32)]) -> Option<Path> {
    let mut path = PathBuilder::new();
    let first = points.first()?;
    path.move_to(first.0, first.1);
    for p in &points[1..] {
        path.line_to(p.0, p.1);
    }
    if points.iter().all(|p| p == first) {
        path.line_to(first.0 + 0.1, first.1);
    }
    path.finish()
}

fn rect(a: (f32, f32), b: (f32, f32)) -> Option<Rect> {
    Rect::from_ltrb(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
        .filter(|r| r.width() >= 1.0 && r.height() >= 1.0)
}

fn arrow(from: (f32, f32), to: (f32, f32), width: f32) -> Option<Path> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = dx.hypot(dy);
    if length < 1.0 {
        return None;
    }
    let head = (width * 5.0).min(length * 0.6);
    let angle = dy.atan2(dx);
    let mut path = PathBuilder::new();
    path.move_to(from.0, from.1);
    path.line_to(to.0, to.1);
    for side in [-0.5_f32, 0.5] {
        path.move_to(to.0, to.1);
        path.line_to(
            to.0 - head * (angle + side).cos(),
            to.1 - head * (angle + side).sin(),
        );
    }
    path.finish()
}

fn plate(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    let r = radius.min(w / 2.0).min(h / 2.0);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.quad_to(x + w, y, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.quad_to(x + w, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.quad_to(x, y + h, x, y + h - r);
    p.line_to(x, y + r);
    p.quad_to(x, y, x + r, y);
    p.close();
    p.finish()
}

#[cfg(test)]
mod tests {
    use super::super::Command;
    use super::*;
    use tiny_skia::Pixmap;

    fn draw(mark: Mark, origin: (f32, f32), bgr: bool) -> Pixmap {
        let now = Instant::now();
        let mut board = Board::default();
        board.apply(Command::Put(mark), now);
        let mut pixmap = Pixmap::new(200, 120).unwrap();
        Painter::new(bgr).board(&mut pixmap.as_mut(), &board, origin, now);
        pixmap
    }

    fn mark(tool: Tool, points: &[(f32, f32)], text: &str) -> Mark {
        Mark {
            id: 1,
            tool,
            ink: Ink::Yellow,
            width: 4.0,
            points: points.to_vec(),
            text: text.to_owned(),
            fades: false,
        }
    }

    fn pixel(p: &Pixmap, x: u32, y: u32) -> (u8, u8, u8, u8) {
        let c = p.pixel(x, y).unwrap().demultiply();
        (c.red(), c.green(), c.blue(), c.alpha())
    }

    const YELLOW: (u8, u8, u8, u8) = (0xF5, 0xB5, 0x2E, 255);

    #[test]
    fn the_box_is_hollow_and_dark_around() {
        let p = draw(
            mark(Tool::Box, &[(150.0, 90.0), (50.0, 30.0)], ""),
            (0.0, 0.0),
            false,
        );
        assert_eq!(pixel(&p, 100, 30), YELLOW);
        assert_eq!(pixel(&p, 100, 60).3, 0, "por dentro continua vendo a tela");
        let edge = pixel(&p, 100, 27);
        assert!(edge.3 > 0 && edge.0 < 0x60, "{edge:?}");
        assert_eq!(pixel(&p, 10, 10).3, 0);
    }

    #[test]
    fn a_monitor_to_the_left_has_negative_positions() {
        let p = draw(
            mark(Tool::Pen, &[(-1900.0, 50.0), (-1800.0, 50.0)], ""),
            (-1920.0, 0.0),
            false,
        );
        assert_eq!(pixel(&p, 60, 50), YELLOW);
    }

    #[test]
    fn the_system_window_wants_blue_first() {
        let p = draw(
            mark(Tool::Pen, &[(20.0, 50.0), (180.0, 50.0)], ""),
            (0.0, 0.0),
            true,
        );
        assert_eq!(pixel(&p, 100, 50), (0x2E, 0xB5, 0xF5, 255));
    }

    #[test]
    fn cover_hides_and_highlight_does_not() {
        let cover = draw(
            mark(Tool::Cover, &[(20.0, 20.0), (180.0, 100.0)], ""),
            (0.0, 0.0),
            false,
        );
        assert_eq!(pixel(&cover, 100, 60).3, 255);
        let light = draw(
            mark(Tool::Highlight, &[(20.0, 50.0), (180.0, 50.0)], ""),
            (0.0, 0.0),
            false,
        );
        let alpha = pixel(&light, 100, 50).3;
        assert!((90..115).contains(&alpha), "{alpha}");
    }

    #[test]
    fn number_and_text_have_letters() {
        for (tool, text, center) in [
            (Tool::Number, "1", (100, 60)),
            (Tool::Text, "Olá", (115, 75)),
        ] {
            let p = draw(mark(tool, &[(100.0, 60.0)], text), (0.0, 0.0), false);
            let dark = (0..200 * 120).filter(|i| {
                let c = pixel(&p, i % 200, i / 200);
                c.3 == 255 && c.0 < 0x60
            });
            assert!(dark.count() > 40, "{tool:?}");
            assert_eq!(pixel(&p, center.0, center.1).3, 255);
        }
    }

    #[test]
    fn degenerate_marks_do_not_panic() {
        for tool in [
            Tool::Pen,
            Tool::Arrow,
            Tool::Box,
            Tool::Circle,
            Tool::Highlight,
            Tool::Number,
            Tool::Text,
            Tool::Cover,
        ] {
            draw(mark(tool, &[(5.0, 5.0)], ""), (0.0, 0.0), false);
            draw(
                mark(tool, &[(5.0, 5.0), (5.0, 5.0)], "é\u{1F600}"),
                (0.0, 0.0),
                false,
            );
            draw(
                mark(tool, &[(-90_000.0, 5.0), (90_000.0, 5.0)], "x"),
                (0.0, 0.0),
                false,
            );
        }
        let dot = draw(mark(Tool::Pen, &[(50.0, 50.0)], ""), (0.0, 0.0), false);
        assert_eq!(pixel(&dot, 50, 50), YELLOW);
    }

    #[test]
    fn the_banner_is_centered_on_the_monitor() {
        let mut p = Pixmap::new(600, 60).unwrap();
        Painter::new(false).banner(
            &mut p.as_mut(),
            "Marina está desenhando",
            (100.0, 0.0, 400.0),
        );
        let row: Vec<_> = (0..600).filter(|x| pixel(&p, *x, 2).3 == 255).collect();
        let middle = (row[0] + row[row.len() - 1]) / 2;
        assert!((298..=301).contains(&middle), "{middle}");
    }
}
