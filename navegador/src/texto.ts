import { Decompress } from 'fzstd';

import { type Clipboard, ClipboardFormat } from './gerado/message_pb';

/** Teto do que se abre: um punhado de bytes comprimidos pode virar gigabytes. */
const MAX = 32 * 1024 * 1024;

export function inflate(data: Uint8Array): Uint8Array {
  const parts: Uint8Array[] = [];
  let total = 0;
  const stream = new Decompress((part) => {
    total += part.length;
    if (total > MAX) throw new Error('Grande demais.');
    parts.push(part.slice());
  });
  stream.push(data, true);
  const all = new Uint8Array(total);
  let at = 0;
  for (const part of parts) {
    all.set(part, at);
    at += part.length;
  }
  return all;
}

/** O texto que copiaram lá. Imagem e texto formatado ficam de fora. */
export function copiedText(clipboards: Clipboard[]): string | undefined {
  const text = clipboards.find((c) => c.format === ClipboardFormat.Text);
  if (!text) return undefined;
  return new TextDecoder().decode(text.compress ? inflate(text.content) : text.content);
}

/** O dia e a hora no nome de um arquivo: "2026-12-31 14h05". */
export function moment(date: Date): string {
  const two = (n: number) => String(n).padStart(2, '0');
  const day = `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
  return `${day} ${two(date.getHours())}h${two(date.getMinutes())}`;
}
