import { type IconName, icon } from './icones';
import { type Ink, type Mark, Marks, type Point, type Tool } from './marcas';
import type { Session } from './sessao';

const TOOLS: [Tool, string, IconName][] = [
  ['pen', 'Caneta', 'pen'],
  ['arrow', 'Seta', 'arrow'],
  ['box', 'Quadrado', 'box'],
  ['circle', 'Círculo', 'circle'],
  ['highlight', 'Destaque', 'highlight'],
  ['number', 'Número', 'number'],
  ['text', 'Texto', 'text'],
  ['cover', 'Cobrir', 'cover'],
  ['eraser', 'Borracha', 'eraser'],
];
const INKS: [Ink, string, string][] = [
  ['yellow', 'Amarelo', '#f5b52e'],
  ['coral', 'Coral', '#ff9c92'],
  ['white', 'Branco', '#ffffff'],
];
const COLOR = Object.fromEntries(INKS.map(([ink, , color]) => [ink, color])) as Record<Ink, string>;
const DARK = '#3a2a06';
const COVER = '#101413';
const FONT = "700 SIZEpx 'Atkinson Hyperlegible Next Variable', sans-serif";

/** Enquanto se desenha, a folha fica por cima da tela: o clique e as teclas param nela. */
export class Drawing {
  readonly marks: Marks;
  private readonly sheet = document.createElement('canvas');
  private readonly field = document.createElement('input');
  private readonly tools: HTMLElement;
  private readonly options: HTMLElement;
  private readonly watcher: ResizeObserver;
  private writingAt?: Point;
  private frame = 0;

  constructor(
    private readonly session: Session,
    private readonly screen: HTMLCanvasElement,
    sides: { left: HTMLElement; right: HTMLElement },
    private readonly onToggle: (active: boolean) => void,
  ) {
    this.marks = new Marks(
      (order) => session.mark(order),
      () => this.refresh(),
    );
    this.sheet.id = 'sheet';
    this.sheet.tabIndex = 0;
    this.sheet.ariaLabel = 'Desenhar por cima da tela';
    this.field.id = 'writing';
    this.field.maxLength = 200;
    this.field.placeholder = 'Escreva e aperte Enter';
    this.field.ariaLabel = 'Texto da marca';
    this.tools = rail('Ferramentas');
    for (const [tool, label, name] of TOOLS) {
      const button = railButton(label, name, () => {
        this.write();
        this.marks.tool = tool;
        this.refresh();
      });
      button.dataset.tool = tool;
      this.tools.append(button);
    }
    this.options = rail('Cor e desfazer');
    for (const [ink, label, color] of INKS) {
      const button = document.createElement('button');
      button.type = 'button';
      button.className = 'ink';
      button.ariaLabel = label;
      button.dataset.ink = ink;
      button.style.setProperty('--ink-color', color);
      button.onclick = () => {
        this.marks.ink = ink;
        this.refresh();
      };
      this.options.append(button);
    }
    const fades = document.createElement('label');
    fades.className = 'fades';
    const check = document.createElement('input');
    check.type = 'checkbox';
    check.className = 'switch';
    check.checked = true;
    check.onchange = () => {
      this.marks.fades = check.checked;
    };
    fades.append(check, 'Some em 5 seg');
    this.options.append(
      fades,
      railButton('Desfazer', 'undo', () => this.marks.undo()),
      railButton('Limpar', 'trash', () => this.marks.clear()),
      railButton('Foto', 'camera', () => this.photo()),
    );
    this.listen();
    this.watcher = new ResizeObserver(() => this.refresh());
    this.watcher.observe(screen);
    this.sheet.hidden = this.tools.hidden = this.options.hidden = this.field.hidden = true;
    screen.parentElement?.append(this.sheet, this.field);
    sides.left.append(this.tools);
    sides.right.append(this.options);
  }

  toggle() {
    if (this.marks.active) this.stop();
    else {
      this.marks.start();
      this.sheet.focus();
      this.onToggle(true);
    }
  }

  /** A tela com o que está desenhado por cima, no tamanho de lá. */
  photo() {
    const { width, height } = this.screen;
    const copy = document.createElement('canvas');
    copy.width = width;
    copy.height = height;
    const c = copy.getContext('2d');
    c?.drawImage(this.screen, 0, 0);
    if (!this.sheet.hidden) c?.drawImage(this.sheet, 0, 0, width, height);
    savePicture(copy);
  }

  private stop() {
    this.write();
    this.marks.stop();
    this.onToggle(false);
  }

  private get scale() {
    return this.screen.getBoundingClientRect().width / (this.session.display?.width ?? 1);
  }

  /** Arrastou para fora da imagem: a marca para na beirada. */
  private at(event: PointerEvent): Point {
    const box = this.screen.getBoundingClientRect();
    const display = this.session.display ?? { x: 0, y: 0 };
    const x = Math.min(box.right, Math.max(box.left, event.clientX)) - box.left;
    const y = Math.min(box.bottom, Math.max(box.top, event.clientY)) - box.top;
    return { x: display.x + x / this.scale, y: display.y + y / this.scale };
  }

  private listen() {
    this.sheet.addEventListener('pointerdown', (event) => {
      if (event.button !== 0) return;
      event.preventDefault();
      this.write();
      this.sheet.focus();
      const at = this.at(event);
      if (this.marks.tool === 'text') return this.ask(at, event);
      this.sheet.setPointerCapture(event.pointerId);
      this.marks.down(at, this.scale);
    });
    this.sheet.addEventListener('pointermove', (event) => {
      if (event.buttons & 1) this.marks.move(this.at(event), this.scale);
    });
    for (const type of ['pointerup', 'pointercancel'] as const) {
      this.sheet.addEventListener(type, () => this.marks.up());
    }
    this.sheet.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') this.stop();
      else if (event.ctrlKey && event.code === 'KeyZ') this.marks.undo();
      else return;
      event.preventDefault();
    });
    this.field.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') this.field.value = '';
      else if (event.key !== 'Enter') return;
      event.preventDefault();
      this.write();
      this.sheet.focus();
    });
  }

  private ask(at: Point, event: PointerEvent) {
    const area = this.sheet.parentElement?.getBoundingClientRect();
    this.writingAt = at;
    this.field.hidden = false;
    this.field.style.left = `${event.clientX - (area?.left ?? 0)}px`;
    this.field.style.top = `${event.clientY - (area?.top ?? 0)}px`;
    this.field.style.background = COLOR[this.marks.ink];
    this.field.focus();
  }

  private write() {
    const at = this.writingAt;
    if (!at) return;
    this.writingAt = undefined;
    this.field.hidden = true;
    this.marks.write(at, this.scale, this.field.value);
    this.field.value = '';
  }

  private refresh() {
    const { active, tool, ink, isEmpty } = this.marks;
    this.tools.hidden = this.options.hidden = !active;
    // Saiu do desenho com marca que não some: ela continua à vista, e o clique passa por ela.
    this.sheet.hidden = !active && isEmpty;
    this.sheet.classList.toggle('drawing', active);
    this.sheet.classList.toggle('typing', tool === 'text');
    for (const button of this.tools.querySelectorAll('button')) {
      button.ariaPressed = String(button.dataset.tool === tool);
    }
    for (const button of this.options.querySelectorAll<HTMLElement>('.ink')) {
      button.ariaPressed = String(button.dataset.ink === ink);
    }
    this.frame ||= requestAnimationFrame(() => {
      this.frame = 0;
      this.paint();
    });
  }

  private paint() {
    const { sheet, screen, scale } = this;
    if (sheet.hidden) return;
    const density = window.devicePixelRatio || 1;
    const { offsetLeft, offsetTop, offsetWidth, offsetHeight } = screen;
    Object.assign(sheet.style, {
      left: `${offsetLeft}px`,
      top: `${offsetTop}px`,
      width: `${offsetWidth}px`,
      height: `${offsetHeight}px`,
    });
    sheet.width = Math.round(offsetWidth * density);
    sheet.height = Math.round(offsetHeight * density);
    const c = sheet.getContext('2d');
    if (!c) return;
    const { x, y } = this.session.display ?? { x: 0, y: 0 };
    c.setTransform(density * scale, 0, 0, density * scale, -x * density * scale, -y * density * scale);
    for (const [mark, visible] of this.marks.visible) {
      c.globalAlpha = visible;
      paintMark(c, mark);
    }
  }

  close() {
    this.watcher.disconnect();
    cancelAnimationFrame(this.frame);
    this.marks.close();
    for (const part of [this.sheet, this.tools, this.options, this.field]) part.remove();
  }
}

/** O mesmo desenho de `libs/ao_lado/src/marks/paint.rs`: mudou aqui, muda lá. */
function paintMark(c: CanvasRenderingContext2D, mark: Mark) {
  const w = mark.width;
  const a = mark.points[0] as Point;
  const b = mark.points.at(-1) as Point;
  const color = COLOR[mark.ink];
  const box = {
    x: Math.min(a.x, b.x),
    y: Math.min(a.y, b.y),
    width: Math.abs(a.x - b.x),
    height: Math.abs(a.y - b.y),
  };
  const big = box.width >= 1 && box.height >= 1;
  c.lineCap = 'round';
  c.lineJoin = 'round';
  const stroke = (path: Path2D, style: string, width: number) => {
    c.strokeStyle = style;
    c.lineWidth = width;
    c.stroke(path);
  };
  const outlined = (path: Path2D) => {
    stroke(path, DARK, w * 1.6);
    stroke(path, color, w);
  };
  const plate = (path: Path2D) => {
    c.fillStyle = color;
    c.fill(path);
    stroke(path, DARK, w * 0.4);
  };
  const path = new Path2D();
  switch (mark.tool) {
    case 'pen':
      return outlined(line(mark.points));
    case 'highlight':
      c.globalAlpha *= 0.4;
      return stroke(line(mark.points), color, w * 5);
    case 'arrow':
      if (Math.hypot(a.x - b.x, a.y - b.y) >= 1) outlined(arrow(a, b, w));
      return;
    case 'box':
      path.roundRect(box.x, box.y, box.width, box.height, w * 1.5);
      if (big) outlined(path);
      return;
    case 'circle':
      path.ellipse(
        box.x + box.width / 2,
        box.y + box.height / 2,
        box.width / 2,
        box.height / 2,
        0,
        0,
        Math.PI * 2,
      );
      if (big) outlined(path);
      return;
    case 'cover':
      c.fillStyle = COVER;
      if (big) c.fillRect(box.x, box.y, box.width, box.height);
      return;
    case 'number': {
      const radius = w * 3.5;
      path.arc(a.x, a.y, radius, 0, Math.PI * 2);
      plate(path);
      c.font = FONT.replace('SIZE', String(radius * 1.2));
      c.fillStyle = DARK;
      c.textAlign = 'center';
      c.textBaseline = 'middle';
      return c.fillText(mark.text, a.x, a.y);
    }
    case 'text': {
      const size = w * 5;
      const pad = size * 0.35;
      c.font = FONT.replace('SIZE', String(size));
      c.textAlign = 'left';
      c.textBaseline = 'middle';
      const width = c.measureText(mark.text).width;
      path.roundRect(a.x, a.y, width + pad * 2, size + pad * 2, size * 0.3);
      plate(path);
      c.fillStyle = DARK;
      return c.fillText(mark.text, a.x + pad, a.y + pad + size / 2);
    }
  }
}

function line(points: Point[]): Path2D {
  const path = new Path2D();
  const [first] = points as [Point];
  path.moveTo(first.x, first.y);
  for (const p of points.slice(1)) path.lineTo(p.x, p.y);
  if (points.every((p) => p.x === first.x && p.y === first.y)) path.lineTo(first.x + 0.1, first.y);
  return path;
}

function arrow(from: Point, to: Point, width: number): Path2D {
  const length = Math.hypot(to.x - from.x, to.y - from.y);
  const direction = Math.atan2(to.y - from.y, to.x - from.x);
  const head = Math.min(width * 5, length * 0.6);
  const path = new Path2D();
  path.moveTo(from.x, from.y);
  path.lineTo(to.x, to.y);
  for (const side of [-0.5, 0.5]) {
    path.moveTo(to.x, to.y);
    path.lineTo(
      to.x - Math.cos(direction + side) * head,
      to.y - Math.sin(direction + side) * head,
    );
  }
  return path;
}

function rail(label: string): HTMLElement {
  const element = document.createElement('div');
  element.className = 'rail';
  element.role = 'toolbar';
  element.ariaLabel = label;
  return element;
}

function railButton(label: string, name: IconName, onClick: () => void) {
  const button = document.createElement('button');
  button.type = 'button';
  button.append(icon(name), label);
  button.onclick = onClick;
  return button;
}

export function savePicture(canvas: HTMLCanvasElement) {
  canvas.toBlob((blob) => {
    if (!blob) return;
    const link = document.createElement('a');
    link.href = URL.createObjectURL(blob);
    const now = new Date();
    const two = (n: number) => String(n).padStart(2, '0');
    const day = `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
    link.download = `Tela ${day} ${two(now.getHours())}h${two(now.getMinutes())}.png`;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
  });
}
