import { expect, it } from 'vitest';

import { dropped } from '../src/soltar';

const file = (name: string) => new File(['x'], name);
const asEntry = (name: string) => ({ name, isDirectory: false, file: (ok: (f: File) => void) => ok(file(name)) });
/** Entrega de dois em dois, como o navegador faz de cem em cem. */
const folder = (name: string, inside: object[]) => ({
  name,
  isDirectory: true,
  createReader: () => {
    const left = [...inside];
    return { readEntries: (ok: (e: object[]) => void) => ok(left.splice(0, 2)) };
  },
});
const drop = (...items: object[]) => dropped({ items } as unknown as DataTransfer);
const item = (entry: object | null, plain?: File) => ({
  webkitGetAsEntry: () => entry,
  getAsFile: () => plain ?? null,
});

it('soltos vão juntos, e cada pasta vai com tudo que tem dentro', async () => {
  const photos = folder('fotos', [
    asEntry('1.png'),
    asEntry('2.png'),
    asEntry('3.png'),
    folder('sub', [asEntry('4.png')]),
  ]);
  const batches = await drop(item(asEntry('a.txt')), item(photos), item(null, file('b.txt')), item(null));
  expect(batches.map((b) => [b.name, b.files.map((f) => f.name)])).toEqual([
    ['2 arquivos', ['a.txt', 'b.txt']],
    ['fotos', ['fotos/1.png', 'fotos/2.png', 'fotos/3.png', 'fotos/sub/4.png']],
  ]);
});

it('pasta vazia não vira uma ida sem nada', async () => {
  expect(await drop(item(folder('vazia', [])))).toEqual([]);
});
