/**
 * Mandar e trazer, sem nada de tela. A ordem das mensagens é a de `libs/base/src/fs.rs`: para cada
 * arquivo vai a medida dele, volta a confirmação (ou a pergunta, se já existe), e aí os pedaços.
 */
import type { MessageInitShape } from '@bufbuild/protobuf';

import {
  type FileAction,
  type FileActionSchema,
  type FileEntry,
  type FileResponse,
  type FileResponseSchema,
  FileType,
} from './gerado/message_pb';
import { inflate } from './texto';

const BLOCK = 128 * 1024;
/**
 * O que pode estar a caminho sem o lado de lá ter confirmado. A rede guarda dezenas de megas no
 * meio: sem este limite a barra enchia antes da hora e a resposta de vida ficava presa atrás.
 */
const MAX_AFLOAT = 2 * 1024 * 1024;

export type Outgoing = { /** Com a pasta, se veio de uma. */ name: string; file: File };
export type Answer = 'replace' | 'skip' | 'replace-all' | 'skip-all';

export type Transfer = {
  id: number;
  direction: 'send' | 'take';
  name: string;
  total: number;
  /** O que já chegou do outro lado, e não o que saiu daqui. */
  moved: number;
  state: 'waiting' | 'moving' | 'asking' | 'done' | 'failed' | 'canceled';
  /** O arquivo que já existe, enquanto pergunta. */
  exists?: string;
  /** Enquanto pergunta: há outros depois deste? */
  more?: boolean;
  /** Quantos ficaram como estavam. */
  skipped: number;
  error?: string;
};

/** Para onde vai o que se traz. Cada arquivo abre, recebe os pedaços e fecha. */
export type Destination = {
  open(name: string): Promise<void>;
  write(data: Uint8Array): Promise<void>;
  close(): Promise<void>;
  /** Desiste do que estava pela metade. */
  abort(): Promise<void>;
};

export type Wire = {
  action(union: MessageInitShape<typeof FileActionSchema>['union']): void;
  response(union: MessageInitShape<typeof FileResponseSchema>['union']): void;
  /** Pede ao lado de lá que devolva este número. Volta depois de tudo o que foi mandado antes. */
  mark(mark: number): void;
};

type Upload = {
  transfer: Transfer;
  files: Outgoing[];
  current: number;
  /** A pessoa já respondeu por todos. */
  always?: boolean;
  confirm?: (send: boolean) => void;
};
type Download = {
  transfer: Transfer;
  to: Destination;
  files: FileEntry[];
  writing: number;
  /** Uma gravação por vez, na ordem em que os pedaços chegaram. */
  queue: Promise<void>;
};

export class Transfers {
  private lastId = 0;
  private readonly uploads = new Map<number, Upload>();
  private readonly downloads = new Map<number, Download>();
  private lastMark = 0;
  /** Pedaços a caminho, na ordem em que saíram. */
  private afloat: { mark: number; bytes: number; transfer: Transfer }[] = [];
  private arrival?: () => void;
  /** As mais novas primeiro. */
  list: Transfer[] = [];

  constructor(
    private readonly wire: Wire,
    private readonly changed: () => void,
  ) {}

  private begin(direction: Transfer['direction'], name: string, total: number): Transfer {
    this.lastId += 1;
    const transfer: Transfer = {
      id: this.lastId,
      direction,
      name,
      total,
      moved: 0,
      state: 'waiting',
      skipped: 0,
    };
    this.list.unshift(transfer);
    this.changed();
    return transfer;
  }

  get busy() {
    return this.uploads.size + this.downloads.size > 0;
  }

  send(folder: string, name: string, files: Outgoing[]): Transfer {
    const total = files.reduce((sum, { file }) => sum + file.size, 0);
    const transfer = this.begin('send', name, total);
    const upload: Upload = { transfer, files, current: 0 };
    this.uploads.set(transfer.id, upload);
    this.wire.action({
      case: 'receive',
      value: {
        id: transfer.id,
        path: folder,
        totalSize: BigInt(total),
        files: files.map(({ name, file }) => ({
          entryType: FileType.File,
          name,
          size: BigInt(file.size),
          modifiedTime: seconds(file),
        })),
      },
    });
    void this.upload(upload).catch((error: Error) => {
      // Arquivo apagado ou mudado aqui no meio do caminho.
      this.wire.response({
        case: 'error',
        value: { id: transfer.id, fileNum: upload.current, error: 'interrompido' },
      });
      this.finish(transfer, 'failed', readable(error));
    });
    return transfer;
  }

  private async upload(upload: Upload) {
    const { transfer, files } = upload;
    const { id } = transfer;
    const alive = () => this.uploads.has(id);
    for (const [fileNum, { file }] of files.entries()) {
      upload.current = fileNum;
      const confirmed = new Promise<boolean>((resolve) => {
        upload.confirm = resolve;
      });
      this.wire.response({
        case: 'digest',
        value: {
          id,
          fileNum,
          lastModified: seconds(file),
          fileSize: BigInt(file.size),
          isUpload: true,
        },
      });
      if (!(await confirmed)) {
        transfer.skipped += 1;
        transfer.total -= file.size;
        this.changed();
        continue;
      }
      if (!alive()) return;
      transfer.state = 'moving';
      for (let at = 0; at < file.size; at += BLOCK) {
        const data = new Uint8Array(await file.slice(at, at + BLOCK).arrayBuffer());
        while (alive() && this.bytesAfloat > MAX_AFLOAT) await this.nextArrival();
        if (!alive()) return;
        this.wire.response({ case: 'block', value: { id, fileNum, data } });
        this.lastMark += 1;
        this.afloat.push({ mark: this.lastMark, bytes: data.length, transfer });
        this.wire.mark(this.lastMark);
      }
      // O pedaço vazio diz que este arquivo acabou, e cria o que não tem nada dentro.
      this.wire.response({ case: 'block', value: { id, fileNum, data: new Uint8Array() } });
    }
    this.wire.response({ case: 'done', value: { id, fileNum: files.length } });
  }

  private get bytesAfloat() {
    return this.afloat.reduce((sum, { bytes }) => sum + bytes, 0);
  }

  private nextArrival() {
    return new Promise<void>((resolve) => {
      const before = this.arrival;
      this.arrival = () => {
        before?.();
        resolve();
      };
    });
  }

  private wake() {
    const { arrival } = this;
    this.arrival = undefined;
    arrival?.();
  }

  /** O lado de lá devolveu a marca: tudo até ela chegou. */
  arrived(mark: number) {
    const landed = this.afloat.filter((piece) => piece.mark <= mark);
    if (landed.length === 0) return;
    this.afloat = this.afloat.filter((piece) => piece.mark > mark);
    for (const { transfer, bytes } of landed) transfer.moved += bytes;
    this.wake();
    this.changed();
  }

  take(path: string, name: string, size: number, to: Destination): Transfer {
    const transfer = this.begin('take', name, size);
    this.downloads.set(transfer.id, {
      transfer,
      to,
      files: [],
      writing: -1,
      queue: Promise.resolve(),
    });
    this.wire.action({ case: 'send', value: { id: transfer.id, path } });
    return transfer;
  }

  /** `true` se a resposta era de uma transferência. */
  receive({ union }: FileResponse): boolean {
    switch (union.case) {
      case 'dir': {
        const download = this.downloads.get(union.value.id);
        if (!download) return false;
        download.files = union.value.entries;
        download.transfer.total = download.files.reduce((sum, f) => sum + Number(f.size), 0);
        this.changed();
        return true;
      }
      case 'digest': {
        const { id, fileNum, isIdentical } = union.value;
        const upload = this.uploads.get(id);
        if (upload) this.exists(upload, fileNum, isIdentical);
        else if (this.downloads.has(id)) this.confirm(id, fileNum, true);
        return true;
      }
      case 'block': {
        const download = this.downloads.get(union.value.id);
        const { fileNum, compressed, data } = union.value;
        if (download) this.write(download, fileNum, compressed ? inflate(data) : data);
        return true;
      }
      case 'done': {
        const upload = this.uploads.get(union.value.id);
        if (upload) this.finish(upload.transfer, 'done');
        const download = this.downloads.get(union.value.id);
        if (download) {
          void download.queue
            .then(() => download.to.close())
            .then(
              () => this.finish(download.transfer, 'done'),
              (error: Error) => this.lose(download, error),
            );
        }
        // Criar pasta também responde assim, e não é daqui.
        return upload !== undefined || download !== undefined;
      }
      case 'error': {
        const { id, error } = union.value;
        const job = this.uploads.get(id) ?? this.downloads.get(id);
        if (!job) return false;
        if ('to' in job) void job.to.abort().catch(() => {});
        this.finish(job.transfer, 'failed', readable(new Error(error)));
        return true;
      }
    }
    return false;
  }

  /** O lado de lá aceitou, ou mandou pular. */
  confirmed({ union }: FileAction) {
    if (union.case !== 'sendConfirm') return;
    const upload = this.uploads.get(union.value.id);
    if (!upload || union.value.fileNum !== upload.current) return;
    upload.confirm?.(union.value.union.case !== 'skip' || !union.value.union.value);
  }

  private confirm(id: number, fileNum: number, send: boolean) {
    this.wire.action({
      case: 'sendConfirm',
      value: {
        id,
        fileNum,
        union: send ? { case: 'offsetBlk', value: 0 } : { case: 'skip', value: true },
      },
    });
  }

  private exists(upload: Upload, fileNum: number, identical: boolean) {
    if (fileNum !== upload.current) return;
    // O mesmo arquivo já está lá: não há o que perguntar.
    if (identical) return this.settle(upload, false);
    if (upload.always !== undefined) return this.settle(upload, upload.always);
    upload.transfer.state = 'asking';
    upload.transfer.exists = upload.files[fileNum]?.name;
    upload.transfer.more = fileNum < upload.files.length - 1;
    this.changed();
  }

  answer(id: number, answer: Answer) {
    const upload = this.uploads.get(id);
    if (!upload || upload.transfer.state !== 'asking') return;
    const send = answer.startsWith('replace');
    if (answer.endsWith('-all')) upload.always = send;
    upload.transfer.state = 'moving';
    upload.transfer.exists = undefined;
    this.settle(upload, send);
    this.changed();
  }

  private settle(upload: Upload, send: boolean) {
    this.confirm(upload.transfer.id, upload.current, send);
    upload.confirm?.(send);
  }

  private write(download: Download, fileNum: number, data: Uint8Array) {
    const { transfer, to } = download;
    download.queue = download.queue.then(async () => {
      if (!this.downloads.has(transfer.id)) return;
      if (fileNum !== download.writing) {
        if (download.writing >= 0) await to.close();
        download.writing = fileNum;
        await to.open(download.files[fileNum]?.name || transfer.name);
      }
      if (data.length > 0) await to.write(data);
      transfer.state = 'moving';
      transfer.moved += data.length;
      this.changed();
    });
    download.queue.catch((error: Error) => this.lose(download, error));
  }

  private lose(download: Download, error: Error) {
    if (!this.downloads.has(download.transfer.id)) return;
    this.wire.action({ case: 'cancel', value: { id: download.transfer.id } });
    void download.to.abort().catch(() => {});
    this.finish(download.transfer, 'failed', readable(error));
  }

  cancel(id: number) {
    const job = this.uploads.get(id) ?? this.downloads.get(id);
    if (!job) return;
    this.wire.action({ case: 'cancel', value: { id } });
    if ('to' in job) void job.to.abort().catch(() => {});
    this.finish(job.transfer, 'canceled');
    if ('confirm' in job) job.confirm?.(false);
  }

  forget(id: number) {
    this.list = this.list.filter((t) => t.id !== id);
    this.changed();
  }

  /** A conexão acabou: o que estava no meio não termina. */
  close(reason: string) {
    for (const { transfer } of [...this.uploads.values()]) this.finish(transfer, 'failed', reason);
    for (const { transfer, to } of [...this.downloads.values()]) {
      void to.abort().catch(() => {});
      this.finish(transfer, 'failed', reason);
    }
  }

  private finish(transfer: Transfer, state: 'done' | 'failed' | 'canceled', error?: string) {
    this.uploads.delete(transfer.id);
    this.downloads.delete(transfer.id);
    transfer.state = state;
    if (state === 'done' && transfer.direction === 'send' && transfer.skipped === 0) {
      transfer.moved = transfer.total;
    }
    // Quem esperava vez para mandar acorda e vê que acabou.
    this.wake();
    transfer.exists = undefined;
    transfer.error = error;
    this.changed();
  }
}

const seconds = (file: File) => BigInt(Math.floor(file.lastModified / 1000));

const KNOWN: [RegExp, string][] = [
  [/denied|os error (5|13)\b|negad/i, 'O computador não deixou mexer nesta pasta.'],
  [/os error (28|112|39)\b|no space|espaço/i, 'O disco ficou cheio.'],
  [/os error (2|3)\b|not found|no such/i, 'O arquivo não está mais lá.'],
  [/NotReadable|could not be read/i, 'Não deu para ler o arquivo daqui.'],
];

/** O erro vem do sistema, cada um no seu idioma. */
export function readable(error: Error): string {
  const text = `${error.name} ${error.message}`;
  return KNOWN.find(([pattern]) => pattern.test(text))?.[1] ?? error.message;
}
