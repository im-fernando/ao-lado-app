// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import expected from '../../libs/ao_lado/fixtures/marks.jsonl?raw';
import { type Mark, Marks, opacity, touches } from '../src/marcas';

let sent: { op: string; [key: string]: unknown }[];
let marks: Marks;
beforeEach(() => {
  vi.useFakeTimers();
  sent = [];
  marks = new Marks(
    (order) => sent.push(JSON.parse(order)),
    () => {},
  );
});
afterEach(() => {
  marks.close();
  vi.useRealTimers();
});
const ops = () => sent.map((s) => s.op);

it('manda exatamente o que o outro lado lê', () => {
  marks.start();
  marks.down({ x: 10, y: 20 }, 1);
  marks.move({ x: 14, y: 26 }, 1);
  marks.up();
  marks.tool = 'number';
  marks.ink = 'coral';
  marks.fades = false;
  marks.down({ x: 100, y: 50 }, 1);
  marks.undo();
  marks.clear();
  marks.stop();
  // O mesmo arquivo que o Rust e o Dart conferem.
  expect(sent).toEqual(
    expected
      .trim()
      .split('\n')
      .map((line) => JSON.parse(line)),
  );
});

it('junta o traço em poucos envios, e a forma vai inteira de novo', () => {
  marks.start();
  marks.down({ x: 0, y: 0 }, 1);
  for (let i = 1; i <= 20; i++) marks.move({ x: i, y: i }, 1);
  vi.advanceTimersByTime(30);
  expect(ops()).toEqual(['start', 'put', 'more']);
  expect(sent[2]?.points).toHaveLength(20);
  marks.up();
  marks.tool = 'box';
  marks.down({ x: 0, y: 0 }, 1);
  marks.move({ x: 5, y: 5 }, 1);
  marks.move({ x: 9, y: 9 }, 1);
  marks.up();
  expect(sent.at(-2)).toMatchObject({
    op: 'put',
    tool: 'box',
    points: [
      [0, 0],
      [9, 9],
    ],
  });
});

it('some em cinco segundos, e o número recomeça', () => {
  marks.start();
  marks.tool = 'number';
  marks.down({ x: 1, y: 1 }, 1);
  marks.down({ x: 2, y: 2 }, 1);
  expect(marks.visible.map(([m]) => m.text)).toEqual(['1', '2']);
  vi.advanceTimersByTime(5_600);
  expect(marks.isEmpty).toBe(true);
  marks.down({ x: 3, y: 3 }, 1);
  expect(marks.visible.map(([m]) => m.text)).toEqual(['1']);
});

it('o traço fica com a mesma grossura para quem vê a tela reduzida', () => {
  marks.start();
  marks.down({ x: 0, y: 0 }, 0.5);
  marks.down({ x: 0, y: 0 }, 0.01);
  expect(sent.filter((s) => s.op === 'put').map((s) => s.width)).toEqual([8, 16]);
});

it('texto perde o que o outro lado recusaria', () => {
  marks.start();
  marks.write({ x: 0, y: 0 }, 1, ' clique\naqui ');
  marks.write({ x: 0, y: 0 }, 1, '   ');
  expect(sent.filter((s) => s.op === 'put').map((s) => s.text)).toEqual(['clique aqui']);
});

it('a borracha pega a borda do quadrado, e não o meio', () => {
  const box = { tool: 'box', width: 4, points: [{ x: 0, y: 0 }, { x: 100, y: 100 }] } as Mark;
  expect(touches(box, { x: 50, y: 2 }, 5)).toBe(true);
  expect(touches(box, { x: 50, y: 50 }, 5)).toBe(false);
  expect(opacity({ ...box, fades: true, done: 0 }, 5_250)).toBe(0.5);
});
