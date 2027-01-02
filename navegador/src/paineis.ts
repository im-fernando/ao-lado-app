/** As peças dos painéis, com o jeito dos do app (`flutter/lib/ao_lado/session_panels.dart`). */
import { type IconName, icon } from './icones';

export function panel(title: string, ...children: (HTMLElement | undefined)[]): HTMLElement {
  const section = make('section', 'panel');
  const heading = make('h2');
  heading.textContent = title;
  section.role = 'dialog';
  section.ariaLabel = title;
  section.append(heading, ...children.filter((c) => c !== undefined));
  return section;
}

export function heading(text: string): HTMLElement {
  const element = make('h3');
  element.textContent = text;
  return element;
}

export function note(text: string): HTMLElement {
  const element = make('p', 'note');
  element.textContent = text;
  return element;
}

const REPOSITORY = 'https://github.com/im-fernando/ao-lado-app';

/** A licença (AGPL) pede que quem usa pela rede ache o código da versão que está no ar. */
export function about(commit: string | undefined): HTMLElement {
  const line = make('p', 'about');
  const link = document.createElement('a');
  link.href = commit ? `${REPOSITORY}/tree/${commit}` : REPOSITORY;
  link.target = '_blank';
  link.rel = 'noopener noreferrer';
  link.textContent = 'Ver o código';
  line.append('Programa livre (AGPL-3.0), feito a partir do RustDesk. ', link);
  return line;
}

export function actionRow(
  label: string,
  name: IconName,
  onTap: (() => void) | undefined,
  detail?: string,
): HTMLElement {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'row';
  button.disabled = onTap === undefined;
  button.append(icon(name), words(label, detail));
  if (onTap) button.onclick = onTap;
  return button;
}

export type Shortcut = [
  label: string,
  what: string,
  onTap: ((event: MouseEvent) => void) | undefined,
];

/** Teclas prontas, duas por linha. O nome de cada uma já diz o que ela faz lá. */
export function keyGrid(keys: Shortcut[]): HTMLElement {
  const grid = make('div', 'keys');
  for (const [label, what, onTap] of keys) {
    const button = document.createElement('button');
    button.type = 'button';
    button.disabled = onTap === undefined;
    button.append(words(label, what));
    if (onTap) button.onclick = onTap;
    grid.append(button);
  }
  return grid;
}

export function switchRow(
  label: string,
  name: IconName,
  value: boolean,
  onChange: (value: boolean) => void,
  detail?: string,
  disabled = false,
): HTMLElement {
  const row = document.createElement('label');
  row.className = disabled ? 'row off' : 'row';
  const check = document.createElement('input');
  check.type = 'checkbox';
  check.className = 'switch';
  check.checked = value;
  check.disabled = disabled;
  check.onchange = () => onChange(check.checked);
  row.append(icon(name), words(label, detail), check);
  return row;
}

export function choices<T>(
  group: string,
  current: T,
  options: [value: T, label: string, detail?: string][],
  onChange: (value: T) => void,
): HTMLElement {
  const list = make('div', 'choices');
  list.role = 'radiogroup';
  for (const [value, label, detail] of options) {
    const row = document.createElement('label');
    const radio = document.createElement('input');
    radio.type = 'radio';
    radio.name = group;
    radio.checked = value === current;
    radio.onchange = () => onChange(value);
    row.append(radio, words(label, detail));
    list.append(row);
  }
  return list;
}

type Box = { x: number; y: number; width: number; height: number };

/** Os monitores de lá, na posição em que estão na mesa. */
export function monitorMap(
  monitors: Box[],
  /** Sem nenhum: todos juntos. */
  current: number | undefined,
  onTap: (index: number) => void,
): HTMLElement {
  const map = make('div', 'monitors');
  const left = Math.min(...monitors.map((m) => m.x));
  const top = Math.min(...monitors.map((m) => m.y));
  const width = Math.max(...monitors.map((m) => m.x + m.width)) - left;
  const height = Math.max(...monitors.map((m) => m.y + m.height)) - top;
  map.style.aspectRatio = `${width} / ${height}`;
  map.style.maxWidth = `${(150 * width) / height}px`;
  monitors.forEach((m, i) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = String(i + 1);
    button.ariaLabel = `Monitor ${i + 1}`;
    button.ariaPressed = String(current === undefined || i === current);
    Object.assign(button.style, {
      left: `${((m.x - left) / width) * 100}%`,
      top: `${((m.y - top) / height) * 100}%`,
      width: `${(m.width / width) * 100}%`,
      height: `${(m.height / height) * 100}%`,
    });
    button.onclick = () => onTap(i);
    map.append(button);
  });
  return map;
}

export type ChatLine = { mine: boolean; text: string };

export function chat(
  lines: ChatLine[],
  there: string,
  onSend: (text: string) => void,
  /** A chamada de voz, em cima das mensagens. */
  ...call: HTMLElement[]
) {
  const list = make('ol', 'chat');
  for (const { mine, text } of lines) {
    const line = make('li', mine ? 'mine' : 'theirs');
    line.textContent = text;
    list.append(line);
  }
  if (lines.length === 0) list.append(note(`Quem está em ${there} vê a mensagem na hora.`));
  const form = document.createElement('form');
  const field = document.createElement('input');
  field.name = 'mensagem';
  field.autocomplete = 'off';
  field.maxLength = 1_000;
  field.placeholder = 'Escreva uma mensagem';
  field.ariaLabel = 'Mensagem';
  const send = document.createElement('button');
  send.type = 'submit';
  send.ariaLabel = 'Mandar';
  send.append(icon('send'));
  form.append(field, send);
  form.onsubmit = (event) => {
    event.preventDefault();
    const text = field.value.trim();
    if (text) onSend(text);
  };
  queueMicrotask(() => {
    list.scrollTop = list.scrollHeight;
  });
  return panel('Conversa', ...call, list, form);
}

/** "Conexão boa" em vez de milissegundos. */
export function connectionQuality(delay: number): string {
  if (delay <= 0) return 'Medindo a conexão';
  if (delay < 100) return 'Conexão boa';
  return delay < 250 ? 'Conexão razoável' : 'Conexão lenta';
}

export function elapsed(milliseconds: number): string {
  const seconds = Math.floor(milliseconds / 1_000);
  return [seconds / 3_600, (seconds / 60) % 60, seconds % 60]
    .map((n) => String(Math.floor(n)).padStart(2, '0'))
    .join(':');
}

function words(label: string, detail?: string): HTMLElement {
  const text = make('span', 'words');
  text.append(label);
  if (detail) {
    const small = make('small');
    small.textContent = detail;
    text.append(small);
  }
  return text;
}

function make(tag: string, className = ''): HTMLElement {
  const element = document.createElement(tag);
  if (className) element.className = className;
  return element;
}
