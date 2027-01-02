import { Paths } from './caminho';
import { connect, type Link, type Server, VERSION } from './conexao';
import { type FileEntry, FileType, type Message } from './gerado/message_pb';
import { ConnType } from './gerado/rendezvous_pb';
import { reasonInPortuguese } from './motivo';
import type { Entry } from './sessao';
import { readable, Transfers } from './transferencia';

/** De lá chega uma medida por segundo. Silêncio deste tamanho é rede morta que não avisou. */
const SILENCE = 15_000;

export type Folder = { path: string; entries: FileEntry[] };
export type FolderEvents = {
  onReady: () => void;
  onFolder: (folder: Folder) => void;
  /** Não deu para abrir, ou para criar. A pasta de antes continua. */
  onRefused: (message: string) => void;
  onTransfers: () => void;
  /** `unreached`: nem chegou a falar com o computador. */
  onEnd: (reason: string, unreached: boolean) => void;
};

export const isFolder = (entry: FileEntry) =>
  entry.entryType === FileType.Dir ||
  entry.entryType === FileType.DirLink ||
  entry.entryType === FileType.DirDrive;

/** Os arquivos do computador de lá: outra conexão, com o próprio passe, porque o motor pede assim. */
export class Folders {
  private link?: Link;
  private ended = false;
  private heardAt = 0;
  private watchdog = 0;
  /** A última pasta pedida: resposta de outra, que demorou, não troca a tela. */
  private asked = '';
  private readonly creating = new Map<number, string>();
  paths = new Paths('');
  folder?: Folder;
  readonly transfers: Transfers;

  constructor(private readonly events: FolderEvents) {
    this.transfers = new Transfers(
      {
        action: (union) => this.link?.send({ case: 'fileAction', value: { union } }),
        response: (union) => this.link?.send({ case: 'fileResponse', value: { union } }),
        mark: (mark) =>
          this.link?.send({ case: 'testDelay', value: { time: BigInt(mark), fromClient: true } }),
      },
      () => events.onTransfers(),
    );
  }

  async open(server: Server, entry: Entry) {
    try {
      const link = await connect(server, entry.engineId, ConnType.FILE_TRANSFER, entry.backup);
      if (this.ended) return link.close();
      this.link = link;
      this.heardAt = performance.now();
      this.watchdog = window.setInterval(() => {
        if (performance.now() - this.heardAt > SILENCE) this.end('A conexão caiu.');
      }, 2_000);
      link.listen(
        (message) => {
          this.heardAt = performance.now();
          this.receive(message, entry);
        },
        () => this.end('A conexão caiu.'),
      );
    } catch (error) {
      this.end((error as Error).message, true);
    }
  }

  private receive({ union }: Message, entry: Entry) {
    switch (union.case) {
      case 'hash':
        return this.link?.send({
          case: 'loginRequest',
          value: {
            username: entry.engineId,
            myId: 'navegador',
            myName: entry.person,
            myPlatform: 'Web',
            version: VERSION,
            aoLadoTicket: entry.ticket,
            union: { case: 'fileTransfer', value: {} },
          },
        });
      case 'loginResponse': {
        const answer = union.value.union;
        if (answer.case === 'error') return this.end(answer.value);
        if (answer.case !== 'peerInfo') return;
        this.paths = new Paths(answer.value.platform);
        // A primeira pasta chega sozinha: a da pessoa que está usando.
        return this.events.onReady();
      }
      case 'testDelay':
        if (!union.value.fromClient) return this.link?.send(union);
        return this.transfers.arrived(Number(union.value.time));
      case 'fileAction':
        return this.transfers.confirmed(union.value);
      case 'fileResponse': {
        const answer = union.value.union;
        if (this.transfers.receive(union.value)) return;
        if (answer.case === 'dir') return this.show(answer.value);
        if (answer.case === 'done' && this.creating.delete(answer.value.id)) return this.reload();
        if (answer.case === 'error') {
          this.creating.delete(answer.value.id);
          this.asked = this.folder?.path ?? '';
          this.events.onRefused(readable(new Error(answer.value.error)));
        }
        return;
      }
      case 'misc':
        if (union.value.union.case === 'closeReason') this.end(union.value.union.value);
    }
  }

  private show({ path, entries }: Folder) {
    if (this.asked && path !== this.asked) return;
    const byName = new Intl.Collator('pt-BR', { numeric: true, sensitivity: 'base' });
    this.folder = {
      path,
      entries: [...entries].sort(
        (a, b) => Number(isFolder(b)) - Number(isFolder(a)) || byName.compare(a.name, b.name),
      ),
    };
    this.events.onFolder(this.folder);
  }

  go(path: string) {
    this.asked = path;
    this.link?.send({
      case: 'fileAction',
      value: { union: { case: 'readDir', value: { path } } },
    });
  }

  reload() {
    if (this.folder) this.go(this.folder.path);
  }

  create(name: string) {
    if (!this.folder) return;
    // Longe dos números das transferências, que começam do um.
    const id = 1_000_000 + this.creating.size + Math.floor(Math.random() * 1_000_000);
    this.creating.set(id, name);
    this.link?.send({
      case: 'fileAction',
      value: {
        union: { case: 'create', value: { id, path: this.paths.join(this.folder.path, name) } },
      },
    });
  }

  private end(reason: string, unreached = false) {
    if (this.ended) return;
    this.close(reasonInPortuguese(reason));
    this.events.onEnd(reasonInPortuguese(reason), unreached);
  }

  close(reason = 'Você saiu antes de terminar.') {
    this.ended = true;
    clearInterval(this.watchdog);
    this.transfers.close(reason);
    this.link?.close();
  }
}
