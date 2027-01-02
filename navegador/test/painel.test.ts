// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { Server } from '../src/conexao';
import type { FolderEvents } from '../src/pastas';
import type { Entry } from '../src/sessao';
import type { Transfer } from '../src/transferencia';

const opened: { events: FolderEvents; transfers: { list: Transfer[]; busy: boolean } }[] = [];
vi.mock('../src/pastas', async (original) => ({
  ...(await original<object>()),
  Folders: class {
    transfers = { list: [] as Transfer[], busy: false };
    constructor(readonly events: FolderEvents) {
      opened.push(this);
    }
    open() {}
    close() {}
    reload() {}
  },
}));
const { FilePanel, summary } = await import('../src/painel');

const job = (over: Partial<Transfer> = {}): Transfer => ({
  id: 1,
  direction: 'send',
  name: 'instalador.exe',
  total: 1000,
  moved: 420,
  state: 'moving',
  skipped: 0,
  ...over,
});
const painted = () => new Promise((resolve) => requestAnimationFrame(resolve));

const setup = () => {
  const root = document.createElement('aside');
  root.hidden = true;
  const progress = vi.fn();
  const news = vi.fn();
  const panel = new FilePanel(root, () => {}, () => {}, progress, news);
  panel.show();
  panel.enter({} as Server, {} as Entry);
  return { root, panel, progress, news };
};
const last = () => {
  const folders = opened.at(-1);
  if (!folders) throw new Error('não abriu');
  return folders;
};
beforeEach(() => {
  opened.length = 0;
});

describe('painel de arquivos', () => {
  it('fechado, diz a porcentagem e avisa quando termina', async () => {
    const { panel, root, progress, news } = setup();
    const going = job();
    const { transfers, events } = last();
    Object.assign(transfers, { list: [going], busy: true });
    panel.close();
    events.onTransfers();
    await painted();
    expect(root.hidden).toBe(true);
    expect(panel.progress).toBe('42%');
    expect(progress).toHaveBeenCalledTimes(1);

    going.state = 'done';
    transfers.busy = false;
    events.onTransfers();
    events.onTransfers();
    await painted();
    expect(panel.progress).toBe('');
    expect(news.mock.calls).toEqual([['Mandado: instalador.exe']]);

    panel.show();
    expect(root.textContent).toContain('Mandado: instalador.exe');
  });

  it('a conexão caiu: o que estava indo continua na lista depois de entrar de novo', async () => {
    const { panel, root } = setup();
    const { transfers, events } = last();
    transfers.list = [job({ state: 'failed', error: 'A conexão caiu.' })];
    events.onTransfers();
    events.onEnd('A conexão caiu.', false);
    panel.enter({} as Server, {} as Entry);
    last().events.onTransfers();
    await painted();
    expect(root.querySelectorAll('.transfers li')).toHaveLength(1);
    expect(root.textContent).toContain('Não foi: instalador.exe');
  });

  it('fechar com tudo pronto não apaga a lista', async () => {
    const { panel, root } = setup();
    const { transfers, events } = last();
    transfers.list = [job({ state: 'done' })];
    events.onTransfers();
    await painted();
    panel.close();
    panel.show();
    panel.enter({} as Server, {} as Entry);
    last().events.onTransfers();
    await painted();
    expect(root.querySelectorAll('.transfers li')).toHaveLength(1);
  });

  it('resume vários, e nunca diz cem por cento antes da hora', () => {
    expect(summary([job({ moved: 1000 })])).toBe('99%');
    expect(summary([job(), job({ moved: 80 })])).toBe('25%');
    expect(summary([job(), job({ state: 'asking' })])).toBe('esperando você');
    expect(summary([job({ state: 'done' })])).toBe('');
  });
});
