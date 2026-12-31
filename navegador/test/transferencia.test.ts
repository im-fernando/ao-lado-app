import { create } from '@bufbuild/protobuf';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { Paths, safeParts } from '../src/caminho';
import {
  FileActionSchema,
  type FileEntry,
  FileResponseSchema,
  type FileTransferBlock,
} from '../src/gerado/message_pb';
import { type Destination, readable, Transfers } from '../src/transferencia';

const tick = () => new Promise((resolve) => setTimeout(resolve, 5));

/** O computador de lá, com o jeito de `src/ui_cm_interface.rs`. */
class There {
  files = new Map<string, Uint8Array>();
  log: string[] = [];
  private jobs = new Map<number, { path: string; names: string[] }>();
  identical = false;
  marks: number[] = [];
  /** Rede lenta: os pedaços saíram daqui e ainda não chegaram. */
  echoes = true;
  transfers = new Transfers(
    {
      action: (union) => this.action(create(FileActionSchema, { union }).union),
      response: (union) => this.response(create(FileResponseSchema, { union }).union),
      mark: (mark) => {
        this.marks.push(mark);
        if (this.echoes) queueMicrotask(() => this.transfers.arrived(mark));
      },
    },
    () => {},
  );

  private tell(union: Parameters<typeof create<typeof FileResponseSchema>>[1]) {
    queueMicrotask(() => this.transfers.receive(create(FileResponseSchema, union)));
  }

  private action(union: ReturnType<typeof create<typeof FileActionSchema>>['union']) {
    this.log.push(union.case ?? '');
    if (union.case === 'receive') {
      const { id, path, files } = union.value;
      this.jobs.set(id, { path, names: files.map((f) => f.name) });
    }
    if (union.case === 'sendConfirm') this.log.push(`  ${union.value.union.case}`);
  }

  private response(union: ReturnType<typeof create<typeof FileResponseSchema>>['union']) {
    if (union.case === 'digest') {
      const { id, fileNum } = union.value;
      const job = this.jobs.get(id);
      if (this.files.has(`${job?.path}/${job?.names[fileNum]}`)) {
        this.tell({
          union: {
            case: 'digest',
            value: { id, fileNum, isUpload: true, isIdentical: this.identical },
          },
        });
      } else {
        const confirm = create(FileActionSchema, {
          union: {
            case: 'sendConfirm',
            value: { id, fileNum, union: { case: 'offsetBlk', value: 0 } },
          },
        });
        queueMicrotask(() => this.transfers.confirmed(confirm));
      }
    } else if (union.case === 'block') this.store(union.value);
    else if (union.case === 'done') this.tell({ union: { case: 'done', value: union.value } });
  }

  private store({ id, fileNum, data }: FileTransferBlock) {
    const job = this.jobs.get(id);
    const name = `${job?.path}/${job?.names[fileNum]}`;
    const key = `${id}:${name}`;
    const before = this.started.has(key) ? (this.files.get(name) as Uint8Array) : new Uint8Array();
    this.started.add(key);
    const all = new Uint8Array(before.length + data.length);
    all.set(before);
    all.set(data, before.length);
    this.files.set(name, all);
  }
  private started = new Set<string>();
}

const file = (name: string, size: number, fill = 1) => ({
  name,
  file: new File([new Uint8Array(size).fill(fill)], name.split('/').at(-1) as string),
});

let there: There;
beforeEach(() => {
  there = new There();
});

describe('mandar', () => {
  it('a barra conta o que chegou lá, e não enche a rede enquanto nada chega', async () => {
    there.echoes = false;
    const sent = there.transfers.send('/x', 'grande', [file('grande', 5 * 1024 * 1024)]);
    await new Promise((resolve) => setTimeout(resolve, 80));
    expect(sent).toMatchObject({ state: 'moving', moved: 0 });
    const afloat = there.marks.length * 128 * 1024;
    expect(afloat).toBeGreaterThan(1024 * 1024);
    expect(afloat).toBeLessThan(3 * 1024 * 1024);
    there.transfers.arrived(there.marks[3] as number);
    expect(sent.moved).toBe(4 * 128 * 1024);
    there.echoes = true;
    there.transfers.arrived(there.marks.at(-1) as number);
    await vi.waitFor(() => expect(sent.state).toBe('done'));
    expect(sent.moved).toBe(sent.total);
  });

  it('cancelar solta quem esperava a rede', async () => {
    there.echoes = false;
    const sent = there.transfers.send('/x', 'grande', [file('grande', 5 * 1024 * 1024)]);
    await new Promise((resolve) => setTimeout(resolve, 80));
    const before = there.marks.length;
    there.transfers.cancel(sent.id);
    await tick();
    expect(sent.state).toBe('canceled');
    expect(there.marks.length).toBe(before);
  });

  it('uma pasta com arquivo vazio chega inteira', async () => {
    const files = [file('fotos/a.png', 300_000), file('fotos/vazio.txt', 0)];
    const transfer = there.transfers.send('/casa', 'fotos', files);
    await tick();
    await tick();
    expect(transfer).toMatchObject({ state: 'done', moved: 300_000, total: 300_000 });
    expect(there.files.get('/casa/fotos/a.png')).toHaveLength(300_000);
    expect(there.files.get('/casa/fotos/vazio.txt')).toHaveLength(0);
  });

  it('já existe: pergunta, e a resposta vale para o resto se a pessoa quiser', async () => {
    for (const name of ['a', 'b', 'c']) there.files.set(`/x/${name}`, new Uint8Array([9]));
    const transfer = there.transfers.send('/x', '3 arquivos', [file('a', 2), file('b', 2), file('c', 2)]);
    await tick();
    expect(transfer).toMatchObject({ state: 'asking', exists: 'a', more: true });
    there.transfers.answer(transfer.id, 'skip');
    await tick();
    expect(transfer).toMatchObject({ state: 'asking', exists: 'b', skipped: 1 });
    there.transfers.answer(transfer.id, 'replace-all');
    await tick();
    expect(transfer).toMatchObject({ state: 'done', skipped: 1 });
    expect(['a', 'b', 'c'].map((n) => there.files.get(`/x/${n}`)?.length)).toEqual([1, 2, 2]);
  });

  it('o mesmo arquivo não vai de novo nem pergunta', async () => {
    there.files.set('/x/a', new Uint8Array([1, 1]));
    there.identical = true;
    const transfer = there.transfers.send('/x', 'a', [file('a', 2)]);
    await tick();
    expect(transfer).toMatchObject({ state: 'done', skipped: 1, moved: 0 });
  });

  it('cancelar para no meio e avisa lá', async () => {
    there.files.set('/x/a', new Uint8Array([9]));
    const transfer = there.transfers.send('/x', 'a', [file('a', 2)]);
    await tick();
    there.transfers.cancel(transfer.id);
    await tick();
    expect(transfer.state).toBe('canceled');
    expect(there.log).toContain('cancel');
    expect(there.files.get('/x/a')).toHaveLength(1);
    expect(there.transfers.busy).toBe(false);
  });
});

describe('trazer', () => {
  const destination = (fail?: string) => {
    const got: string[] = [];
    const to: Destination = {
      open: async (name) => void got.push(`abre ${name}`),
      write: async (data) => {
        if (fail) throw new Error(fail);
        got.push(`${data.length}`);
      },
      close: async () => void got.push('fecha'),
      abort: async () => void got.push('desiste'),
    };
    return { got, to };
  };
  const say = (union: Parameters<typeof create<typeof FileResponseSchema>>[1]) =>
    there.transfers.receive(create(FileResponseSchema, union));
  const block = (id: number, fileNum: number, size: number) =>
    say({ union: { case: 'block', value: { id, fileNum, data: new Uint8Array(size) } } });

  it('grava um arquivo depois do outro, na ordem', async () => {
    const { got, to } = destination();
    const { id } = there.transfers.take('/x/fotos', 'fotos', 0, to);
    const entries = [
      { name: 'a.png', size: 5n },
      { name: 'sub/b.png', size: 2n },
    ] as FileEntry[];
    say({ union: { case: 'dir', value: { id, path: '/x/fotos', entries } } });
    say({ union: { case: 'digest', value: { id, fileNum: 0 } } });
    expect(there.log).toEqual(['send', 'sendConfirm', '  offsetBlk']);
    block(id, 0, 5);
    block(id, 0, 0);
    block(id, 1, 2);
    block(id, 1, 0);
    say({ union: { case: 'done', value: { id, fileNum: 2 } } });
    await tick();
    expect(got).toEqual(['abre a.png', '5', 'fecha', 'abre sub/b.png', '2', 'fecha']);
    expect(there.transfers.list[0]).toMatchObject({ state: 'done', moved: 7, total: 7 });
  });

  it('sem onde gravar, para lá também e diz por quê', async () => {
    const { got, to } = destination('disco daqui cheio');
    const { id } = there.transfers.take('/x/a', 'a', 5, to);
    block(id, 0, 5);
    await tick();
    expect(got.at(-1)).toBe('desiste');
    expect(there.log).toContain('cancel');
    expect(there.transfers.list[0]).toMatchObject({ state: 'failed', error: 'disco daqui cheio' });
  });

  it('resposta que não é de transferência passa adiante', () => {
    expect(say({ union: { case: 'done', value: { id: 1_000_001 } } })).toBe(false);
  });

  it('a conexão cai no meio: nada fica pendurado', async () => {
    const { to } = destination();
    there.transfers.take('/x/a', 'a', 5, to);
    there.transfers.close('A conexão caiu.');
    expect(there.transfers.list[0]).toMatchObject({ state: 'failed', error: 'A conexão caiu.' });
    expect(there.transfers.busy).toBe(false);
  });
});

describe('caminhos', () => {
  it('anda pelo Windows até a lista de discos', () => {
    const w = new Paths('Windows');
    expect(w.join('C:\\Users\\Ana', 'Desktop')).toBe('C:\\Users\\Ana\\Desktop');
    expect(w.parent('C:\\Users\\Ana')).toBe('C:\\Users');
    expect(w.parent('C:\\Users')).toBe('C:\\');
    expect(w.parent('C:\\')).toBe('/');
    expect(w.parent('/')).toBeNull();
    expect(w.join('/', 'D:')).toBe('D:\\');
    expect(w.name('C:\\')).toBe('C:');
  });

  it('e pelo Linux até a raiz', () => {
    const l = new Paths('Linux');
    expect(l.join('/', 'home')).toBe('/home');
    expect(l.parent('/home/ana')).toBe('/home');
    expect(l.parent('/home')).toBe('/');
    expect(l.parent('/')).toBeNull();
  });

  it('nome que sairia da pasta é recusado', () => {
    expect(safeParts('fotos\\a.png')).toEqual(['fotos', 'a.png']);
    for (const bad of ['../a', 'x/../../a', 'C:\\a', '', '..']) {
      expect(() => safeParts(bad), bad).toThrow();
    }
  });

  it('erro do sistema vira frase', () => {
    expect(readable(new Error('Acesso negado. (os error 5)'))).toMatch(/não deixou/);
    expect(readable(new Error('There is not enough space (os error 112)'))).toMatch(/cheio/);
  });
});
