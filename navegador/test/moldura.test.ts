// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { type Action, Bar } from '../src/barra';
import { about, chat, connectionQuality, elapsed } from '../src/paineis';
import { fitted } from '../src/quadro';

describe('moldura', () => {
  it('fica do tamanho da imagem, e não da área', () => {
    const image = { width: 1920, height: 1080 };
    expect(fitted(image, { width: 960, height: 900 })).toEqual({ width: 960, height: 540 });
    expect(fitted(image, { width: 2000, height: 540 })).toEqual({ width: 960, height: 540 });
    // Tela de lá menor que a daqui: cresce até caber.
    expect(fitted({ width: 800, height: 600 }, { width: 1600, height: 1200 }).width).toBe(1600);
    expect(fitted(image, { width: 100, height: 100 }, 1)).toEqual(image);
  });

  it('leva ao código da versão que está no ar', () => {
    const link = (commit?: string) => about(commit).querySelector('a')?.href;
    expect(link('abc123')).toBe('https://github.com/im-fernando/ao-lado-app/tree/abc123');
    expect(link()).toBe('https://github.com/im-fernando/ao-lado-app');
  });

  it('fala da conexão como gente', () => {
    expect([0, 40, 180, 400].map(connectionQuality)).toEqual([
      'Medindo a conexão',
      'Conexão boa',
      'Conexão razoável',
      'Conexão lenta',
    ]);
    expect(elapsed(3_723_000)).toBe('01:02:03');
  });
});

describe('barra', () => {
  let parts: { bar: HTMLElement; tab: HTMLElement; sheet: HTMLElement };
  let bar: Bar;
  const onClose = vi.fn();
  const tapped = vi.fn();
  const actions = (): Action[] => [
    { id: 'control', label: 'Controlar', icon: 'control', active: true, onTap: tapped },
    { id: 'chat', label: 'Conversa', icon: 'chat', badge: 2, panel: () => chat([], 'X', () => {}) },
    { id: 'full', label: 'Tela cheia', icon: 'full' },
  ];
  beforeEach(() => {
    const make = () => document.body.appendChild(document.createElement('div'));
    document.body.replaceChildren();
    parts = { bar: make(), tab: make(), sheet: make() };
    bar = new Bar(parts, { onExitFull: () => {}, onClose });
    onClose.mockReset();
    bar.show(actions(), 'Você está em X');
  });
  const button = (id: string) => parts.bar.querySelector(`#${id}`) as HTMLButtonElement;

  it('com painel aberto, é ele que fica marcado; Esc fecha e devolve o teclado', () => {
    expect(button('control').ariaPressed).toBe('true');
    button('chat').click();
    expect(parts.sheet.hidden).toBe(false);
    expect(button('chat').ariaPressed).toBe('true');
    expect(button('control').ariaPressed).toBe('false');
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(parts.sheet.hidden).toBe(true);
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('mensagem que chega não apaga o que se estava escrevendo', () => {
    button('chat').click();
    const field = () => parts.sheet.querySelector('form input') as HTMLInputElement;
    field().value = 'meia fra';
    bar.show(actions(), 'Você está em X');
    expect(field().value).toBe('meia fra');
    expect(document.activeElement).toBe(field());
  });

  it('em tela cheia os mesmos botões têm nome, mesmo só com o desenho', () => {
    const names = [...parts.tab.querySelectorAll('button')].map((b) => b.ariaLabel ?? b.textContent?.trim());
    expect(names).toEqual(['Controlar', 'Conversa, 2 por ler', 'Sair da tela cheia']);
  });
});
