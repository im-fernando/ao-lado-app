/**
 * O que se desenha por cima da tela de lá: guarda para mostrar aqui e manda para lá. As posições são
 * as da área de trabalho de lá. É a mesma conversa do app (`flutter/lib/ao_lado/marks.dart` e
 * `libs/ao_lado/src/marks.rs`): mudou aqui, muda nos dois.
 */
export const MARKS_CHANNEL = 'ao-lado/marks';
/** Como o computador de lá diz que sabe mostrar marcas. */
export const MARKS_SUPPORT = 'ao_lado_marks';

const FADE_AFTER = 5_000;
const FADE_FOR = 500;
const SEND_EVERY = 30;
const MAX_POINTS = 4_000;
const MAX_TEXT = 200;

export type Tool =
  | 'pen'
  | 'arrow'
  | 'box'
  | 'circle'
  | 'highlight'
  | 'number'
  | 'text'
  | 'cover'
  | 'eraser';
export type Ink = 'yellow' | 'coral' | 'white';
export type Point = { x: number; y: number };

export type Mark = {
  id: number;
  tool: Tool;
  ink: Ink;
  width: number;
  points: Point[];
  text: string;
  fades: boolean;
  done?: number;
};

const round = (value: number) => Math.round(value * 10) / 10;
const pairs = (points: Point[]) => points.map((p) => [round(p.x), round(p.y)]);
const isFreehand = (mark: Mark) => mark.tool === 'pen' || mark.tool === 'highlight';

export class Marks {
  private marks: Mark[] = [];
  private lastId = 0;
  private current?: Mark;
  private unsent: Point[] = [];
  private reshaped = false;
  private sending = 0;
  private fading = 0;
  active = false;
  tool: Tool = 'pen';
  ink: Ink = 'yellow';
  /** Vale para as próximas: apagar sozinho o que já está lá seria surpresa. */
  fades = true;

  constructor(
    private readonly send: (order: string) => void,
    private readonly changed: () => void,
  ) {}

  get isEmpty() {
    return this.marks.length === 0;
  }

  get visible(): [Mark, number][] {
    return this.marks
      .map((mark): [Mark, number] => [mark, opacity(mark)])
      .filter(([, visible]) => visible > 0);
  }

  private order(order: object) {
    this.send(JSON.stringify(order));
  }

  private put(mark: Mark) {
    const { id, tool, ink, width, points, text, fades } = mark;
    this.order({ op: 'put', id, tool, ink, width, points: pairs(points), text, fades });
  }

  start() {
    if (this.active) return;
    this.active = true;
    this.order({ op: 'start' });
    this.changed();
  }

  stop() {
    if (!this.active) return;
    this.up();
    this.active = false;
    this.order({ op: 'stop' });
    this.changed();
  }

  /** `scale`: quanto a tela de lá está reduzida aqui. O traço sai com a mesma grossura para mim. */
  down(at: Point, scale: number) {
    if (!this.active) return;
    this.up();
    if (this.tool === 'eraser') return this.erase(at, 10 / scale);
    if (this.tool === 'text') return;
    if (this.tool === 'number') this.finish(this.add(at, scale, 'number', `${this.nextNumber()}`));
    else this.current = this.add(at, scale, this.tool, '');
    this.changed();
  }

  move(at: Point, scale: number) {
    if (!this.active) return;
    if (this.tool === 'eraser') return this.erase(at, 10 / scale);
    const mark = this.current;
    if (!mark) return;
    if (isFreehand(mark)) {
      const last = mark.points.at(-1);
      if (mark.points.length >= MAX_POINTS || (at.x === last?.x && at.y === last.y)) return;
      mark.points.push(at);
      this.unsent.push(at);
    } else {
      mark.points.length = 1;
      mark.points.push(at);
      this.reshaped = true;
    }
    this.sending ||= window.setTimeout(() => this.flush(), SEND_EVERY);
    this.changed();
  }

  up() {
    const mark = this.current;
    if (!mark) return;
    this.flush();
    this.current = undefined;
    this.finish(mark);
    this.changed();
  }

  write(at: Point, scale: number, text: string) {
    const line = text.replace(/[\x00-\x1f\x7f-\x9f]/g, ' ').trim();
    if (!this.active || !line) return;
    this.finish(this.add(at, scale, 'text', [...line].slice(0, MAX_TEXT).join('')));
    this.changed();
  }

  erase(at: Point, reach: number) {
    const hit = this.marks.filter((mark) => touches(mark, at, reach));
    for (const mark of hit) this.remove(mark);
    if (hit.length > 0) this.changed();
  }

  undo() {
    this.up();
    const last = this.marks.at(-1);
    if (!last) return;
    this.remove(last);
    this.changed();
  }

  clear() {
    this.current = undefined;
    this.unsent = [];
    this.reshaped = false;
    this.marks = [];
    this.order({ op: 'clear' });
    this.changed();
  }

  /** O acesso acabou: não há mais para quem mandar. */
  close() {
    clearTimeout(this.sending);
    clearTimeout(this.fading);
    this.marks = [];
    this.current = undefined;
    this.active = false;
  }

  private add(at: Point, scale: number, tool: Tool, text: string): Mark {
    this.lastId += 1;
    const mark: Mark = {
      id: this.lastId,
      tool,
      ink: this.ink,
      width: round(Math.min(16, Math.max(3, 4 / scale))),
      points: [at],
      text,
      fades: this.fades,
    };
    this.marks.push(mark);
    this.put(mark);
    return mark;
  }

  private finish(mark: Mark) {
    mark.done = Date.now();
    this.order({ op: 'done', id: mark.id });
    this.scheduleFade();
  }

  private remove(mark: Mark) {
    this.marks = this.marks.filter((m) => m !== mark);
    this.order({ op: 'remove', id: mark.id });
  }

  private nextNumber() {
    const numbers = this.visible.filter(([m]) => m.tool === 'number').map(([m]) => Number(m.text));
    return Math.max(0, ...numbers) + 1;
  }

  private flush() {
    clearTimeout(this.sending);
    this.sending = 0;
    const mark = this.current;
    if (!mark) return;
    if (this.unsent.length > 0) {
      this.order({ op: 'more', id: mark.id, points: pairs(this.unsent) });
      this.unsent = [];
    }
    if (this.reshaped) {
      this.reshaped = false;
      this.put(mark);
    }
  }

  private scheduleFade() {
    clearTimeout(this.fading);
    const now = Date.now();
    this.marks = this.marks.filter((mark) => opacity(mark, now) > 0);
    const waits = this.marks
      .filter((mark) => mark.fades && mark.done !== undefined)
      .map((mark) => Math.max(SEND_EVERY, (mark.done ?? 0) + FADE_AFTER - now));
    if (waits.length === 0) return;
    this.fading = window.setTimeout(() => {
      this.scheduleFade();
      this.changed();
    }, Math.min(...waits));
  }
}

export function opacity(mark: Mark, now = Date.now()): number {
  if (!mark.fades || mark.done === undefined) return 1;
  return Math.min(1, Math.max(0, 1 - (now - mark.done - FADE_AFTER) / FADE_FOR));
}

/** Se a borracha passou perto o bastante. */
export function touches(mark: Mark, at: Point, reach: number): boolean {
  const near = reach + mark.width;
  const a = mark.points[0] as Point;
  const b = mark.points.at(-1) as Point;
  const within = (left: number, top: number, right: number, bottom: number) =>
    at.x >= left && at.x <= right && at.y >= top && at.y <= bottom;
  const around = (margin: number) =>
    within(
      Math.min(a.x, b.x) - margin,
      Math.min(a.y, b.y) - margin,
      Math.max(a.x, b.x) + margin,
      Math.max(a.y, b.y) + margin,
    );
  switch (mark.tool) {
    case 'pen':
    case 'highlight':
    case 'arrow':
      if (mark.points.length === 1) return distance(a, at) <= near;
      return mark.points.some((p, i) => i > 0 && toSegment(at, mark.points[i - 1] as Point, p) <= near);
    case 'box':
      return around(near) && !around(-near);
    case 'circle':
    case 'cover':
      return around(near);
    case 'number':
      return distance(a, at) <= mark.width * 3.5 + reach;
    case 'text': {
      const size = mark.width * 5;
      const width = size * (mark.text.length * 0.6 + 0.7);
      return within(a.x - reach, a.y - reach, a.x + width + reach, a.y + size * 1.7 + reach);
    }
    case 'eraser':
      return false;
  }
}

const distance = (a: Point, b: Point) => Math.hypot(a.x - b.x, a.y - b.y);

function toSegment(p: Point, a: Point, b: Point): number {
  const ab = { x: b.x - a.x, y: b.y - a.y };
  const length = ab.x ** 2 + ab.y ** 2;
  if (length === 0) return distance(p, a);
  const t = Math.min(1, Math.max(0, ((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / length));
  return distance(p, { x: a.x + ab.x * t, y: a.y + ab.y * t });
}
