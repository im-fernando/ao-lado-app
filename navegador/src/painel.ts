import { safeParts } from './caminho';
import type { Server } from './conexao';
import { asDownload, asFolder, canTakeFolders, MAX_DOWNLOAD } from './destino';
import { type FileEntry, FileType } from './gerado/message_pb';
import { type IconName, icon } from './icones';
import { type Folder, Folders, isFolder } from './pastas';
import type { Entry } from './sessao';
import { SecondTry } from './reserva';
import { type Batch, dropped, together } from './soltar';
import type { Answer, Transfer } from './transferencia';

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'];

export function size(bytes: number): string {
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toLocaleString('pt-BR', { maximumFractionDigits: digits })} ${UNITS[unit]}`;
}

export type Rights = { send: boolean; take: boolean };

/** Os arquivos de lá, ao lado da tela. Daqui se arrasta para dentro, porque o navegador não lista o disco. */
export class FilePanel {
  private folders?: Folders;
  private readonly way: SecondTry<string>;
  private rights: Rights = { send: false, take: false };
  private readonly list = make('ul', 'files');
  private readonly title = make('h2');
  private readonly up: HTMLButtonElement;
  private readonly send: HTMLButtonElement;
  private readonly create: HTMLButtonElement;
  private readonly notice = make('p', 'notice');
  private readonly transfers = make('ul', 'transfers');
  private readonly picker = document.createElement('input');
  /** O que soltaram antes de a pasta abrir. */
  private waiting: DataTransfer | Batch[] | undefined;
  private refreshing = 0;

  constructor(
    private readonly root: HTMLElement,
    /** Outro passe, para esta conexão. */
    ask: (backup: boolean) => void,
    private readonly onClose?: () => void,
    /** Mudou o que se diz com o painel fechado. */
    private readonly onProgress?: () => void,
    /** Terminou com o painel fechado. */
    private readonly onNews?: (text: string) => void,
  ) {
    this.way = new SecondTry(ask);
    this.up = action('Voltar uma pasta', 'up', () => {
      const folder = this.folders?.folder;
      const parent = folder && this.folders?.paths.parent(folder.path);
      if (parent) this.go(parent);
    });
    const reload = action('Atualizar', 'reload', () => this.folders?.reload());
    this.create = action('Nova pasta', 'plus', () => this.newFolder());
    const bar = make('div', 'bar');
    bar.append(this.up, this.title, this.create, reload);
    if (onClose) bar.append(action('Fechar os arquivos', 'x', () => this.close()));
    this.picker.type = 'file';
    this.picker.multiple = true;
    this.picker.hidden = true;
    this.picker.onchange = () => {
      const files = [...(this.picker.files ?? [])].map((file) => ({ name: file.name, file }));
      this.picker.value = '';
      this.sendAll(together(files));
    };
    this.send = document.createElement('button');
    this.send.type = 'button';
    this.send.className = 'main';
    this.send.textContent = 'Mandar arquivos para esta pasta';
    this.send.onclick = () => this.picker.click();
    this.notice.role = 'alert';
    this.notice.hidden = true;
    this.transfers.ariaLabel = 'Indo e vindo';
    root.append(bar, this.notice, this.list, this.send, this.picker, this.transfers);
    // Fechar a aba no meio perderia o que está indo.
    window.addEventListener('beforeunload', (event) => {
      if (this.folders?.transfers.busy) event.preventDefault();
    });
  }

  get isOpen() {
    return !this.root.hidden;
  }

  allow(rights: Rights) {
    this.rights = rights;
    this.send.hidden = this.create.hidden = !rights.send;
  }

  get busy() {
    return this.folders?.transfers.busy ?? false;
  }

  show() {
    this.root.hidden = false;
    if (this.folders) return;
    this.say('Abrindo a pasta…');
    this.way.start();
  }

  /** Chegou o passe. */
  enter(server: Server, entry: Entry) {
    const failure = this.way.granted(entry.backup !== undefined);
    if (failure) return this.offer(failure);
    if (entry.backup) this.say('Abrindo pelo caminho de reserva…');
    this.folders?.close();
    const opened = new Folders({
      onReady: () => this.say(),
      onFolder: (folder) => this.paint(folder),
      onRefused: (message) => this.say(message),
      onTransfers: () => {
        // Muda a cada pedaço, centenas por segundo num disco rápido.
        this.refreshing ||= requestAnimationFrame(() => {
          this.refreshing = 0;
          this.paintTransfers();
        });
      },
      onEnd: (reason, unreached) => {
        if (this.folders !== opened) return;
        const shown = unreached ? this.way.missed(reason) : reason;
        if (!shown) return;
        this.keep();
        this.folders = undefined;
        this.list.replaceChildren();
        this.offer(shown);
      },
    });
    this.keep();
    this.folders = opened;
    void opened.open(server, entry);
  }
  /** O que já tinha ido ou vindo antes de a conexão cair continua na lista. */
  private past: Transfer[] = [];
  private keep() {
    const now = this.folders?.transfers.list ?? [];
    this.past = [...now, ...this.past.filter((t) => !now.includes(t))];
  }

  refused(message: string) {
    this.offer(this.way.refused() ?? message);
  }

  /** Diz o que houve, e deixa tentar de novo. */
  private offer(message: string) {
    this.say(message, () => {
      this.say('Abrindo a pasta…');
      this.way.start();
    });
  }

  close() {
    // Com algo indo ou vindo, só esconde: abrir de novo mostra em que pé está.
    if (this.busy) this.root.hidden = true;
    else {
      // A conexão fecha, mas o que já foi e veio continua na lista até a pessoa tirar.
      this.folders?.close();
      this.keep();
      this.folders = undefined;
      this.list.replaceChildren();
      this.root.hidden = true;
    }
    this.onClose?.();
  }

  /** O acesso acabou. */
  end() {
    this.folders?.close();
    this.folders = undefined;
    this.past = [];
    this.progress = '';
    this.waiting = undefined;
    this.root.hidden = true;
    this.list.replaceChildren();
    this.transfers.replaceChildren();
    this.title.textContent = '';
    this.say();
  }

  say(message?: string, again?: () => void) {
    this.notice.hidden = message === undefined;
    this.notice.replaceChildren(message ?? '');
    if (again) {
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = 'Tentar de novo';
      button.onclick = again;
      this.notice.append(' ', button);
    }
  }

  private go(path: string) {
    this.say();
    this.folders?.go(path);
  }

  private newFolder() {
    const field = document.createElement('input');
    field.className = 'new-folder';
    field.placeholder = 'Nome da pasta e Enter';
    field.ariaLabel = 'Nome da pasta nova';
    field.maxLength = 200;
    field.onkeydown = (event) => {
      if (event.key !== 'Enter' && event.key !== 'Escape') return;
      this.say();
      if (event.key === 'Enter') this.makeFolder(field.value.trim());
    };
    this.notice.hidden = false;
    this.notice.replaceChildren(field);
    field.focus();
  }

  private makeFolder(name: string) {
    if (!name) return;
    if (/[\\/:*?"<>|]/.test(name) || name === '.' || name === '..') {
      this.say('O nome não pode ter \\ / : * ? " < > |');
      return;
    }
    this.folders?.create(name);
  }

  private paint({ path, entries }: Folder) {
    const paths = this.folders?.paths;
    if (!paths) return;
    this.title.textContent = paths.name(path);
    this.title.title = path;
    this.up.disabled = paths.parent(path) === null;
    // Na lista de discos não há onde gravar.
    this.send.disabled = this.create.disabled = path === '/' && paths.name('/') === 'Discos';
    this.list.replaceChildren(...entries.map((entry) => this.row(entry, paths.join(path, entry.name))));
    if (entries.length === 0) {
      const empty = make('li', 'empty');
      empty.textContent = this.rights.send ? 'Pasta vazia. Solte arquivos aqui.' : 'Pasta vazia.';
      this.list.append(empty);
    }
    this.list.scrollTop = 0;
    if (this.waiting) {
      const waiting = this.waiting;
      this.waiting = undefined;
      if (Array.isArray(waiting)) this.sendAll(waiting);
    }
  }

  private row(entry: FileEntry, path: string): HTMLElement {
    const row = make('li');
    const folder = isFolder(entry);
    const name = document.createElement(folder ? 'button' : 'span');
    name.className = 'name';
    const label = make('span', 'label');
    label.textContent = entry.name;
    label.title = entry.name;
    name.append(
      icon(entry.entryType === FileType.DirDrive ? 'drive' : folder ? 'folder' : 'file'),
      label,
    );
    if (folder) (name as HTMLButtonElement).onclick = () => this.go(path);
    else {
      const detail = make('small');
      detail.textContent = [size(Number(entry.size)), when(entry.modifiedTime)].filter(Boolean).join(' · ');
      label.append(detail);
    }
    row.append(name);
    const canTake =
      this.rights.take && entry.entryType !== FileType.DirDrive && (!folder || canTakeFolders());
    if (canTake) {
      row.append(action(`Trazer ${entry.name}`, 'download', () => void this.take(entry, path)));
    }
    return row;
  }

  private async take(entry: FileEntry, path: string) {
    const transfers = this.folders?.transfers;
    if (!transfers) return;
    const bytes = Number(entry.size);
    if (bytes > MAX_DOWNLOAD) return this.say('Este arquivo é grande demais para o navegador. Use o app.');
    try {
      const to = isFolder(entry) ? await asFolder(entry.name) : asDownload();
      if (!to) return;
      transfers.take(path, safeParts(entry.name).at(-1) as string, bytes, to);
    } catch (error) {
      this.say((error as Error).message);
    }
  }

  /** Soltaram em qualquer lugar da página: vai para a pasta aberta, ou para a primeira que abrir. */
  async drop(data: DataTransfer) {
    const batches = await dropped(data);
    if (this.folders?.folder) this.sendAll(batches);
    else this.waiting = batches;
  }

  private sendAll(batches: Batch[]) {
    const { folders } = this;
    const folder = folders?.folder;
    if (!folders || !folder || !this.rights.send) return;
    if (this.send.disabled) return this.say('Abra um disco antes de mandar.');
    this.say();
    for (const { name, files } of batches) folders.transfers.send(folder.path, name, files);
  }

  private paintTransfers() {
    const { folders } = this;
    const now = folders?.transfers.list ?? [];
    const finished = now.some((t) => t.state === 'done' && t.direction === 'send' && !this.seen.has(t));
    for (const t of now) if (t.state === 'done') this.seen.add(t);
    if (finished) folders?.reload();
    this.tell(now);
    this.transfers.replaceChildren(
      ...[...now, ...this.past.filter((t) => !now.includes(t))].map((transfer) => this.transferRow(transfer)),
    );
  }
  /** O botão da barra mostra isto: fechar o painel não esconde em que pé está. */
  progress = '';
  private readonly told = new WeakSet<Transfer>();
  private tell(now: Transfer[]) {
    const progress = summary(now);
    const changed = progress !== this.progress;
    this.progress = progress;
    if (changed) this.onProgress?.();
    for (const t of now) {
      if ((t.state !== 'done' && t.state !== 'failed') || this.told.has(t)) continue;
      this.told.add(t);
      if (!this.isOpen) this.onNews?.(describe(t));
    }
  }
  /** As que já fizeram a pasta ser lida de novo. */
  private readonly seen = new WeakSet<Transfer>();

  private transferRow(transfer: Transfer): HTMLElement {
    const row = make('li', transfer.state);
    const text = make('p');
    text.textContent = describe(transfer);
    row.append(text);
    const all = this.folders?.transfers;
    if (transfer.state === 'waiting' || transfer.state === 'moving') {
      const bar = document.createElement('progress');
      bar.ariaLabel = transfer.name;
      if (transfer.total > 0) {
        bar.max = transfer.total;
        bar.value = transfer.moved;
      }
      row.append(bar);
    }
    if (transfer.state === 'asking') {
      const answers = make('div', 'answers');
      const options: [Answer, string][] = [
        ['replace', 'Trocar'],
        ['skip', 'Pular'],
      ];
      if (transfer.more) options.push(['replace-all', 'Trocar todos'], ['skip-all', 'Pular todos']);
      for (const [answer, label] of options) {
        const button = document.createElement('button');
        button.type = 'button';
        button.textContent = label;
        button.onclick = () => all?.answer(transfer.id, answer);
        answers.append(button);
      }
      row.append(answers);
    }
    const over = ['done', 'failed', 'canceled'].includes(transfer.state);
    row.append(
      action(over ? 'Tirar da lista' : 'Cancelar', 'x', () => {
        if (!over) return all?.cancel(transfer.id);
        this.past = this.past.filter((t) => t !== transfer);
        all?.forget(transfer.id);
        this.paintTransfers();
      }),
    );
    return row;
  }
}

/** Vazio quando não há nada indo nem vindo. */
export function summary(list: Transfer[]): string {
  if (list.some((t) => t.state === 'asking')) return 'esperando você';
  const going = list.filter((t) => t.state === 'moving' || t.state === 'waiting');
  const total = going.reduce((sum, t) => sum + t.total, 0);
  if (going.length === 0) return '';
  const moved = going.reduce((sum, t) => sum + t.moved, 0);
  // Cem por cento é só quando o lado de lá diz que terminou, e aí some daqui.
  return `${total > 0 ? Math.min(99, Math.floor((moved / total) * 100)) : 0}%`;
}

export function describe(t: Transfer): string {
  const verb = {
    waiting: t.direction === 'send' ? 'Mandando' : 'Trazendo',
    moving: t.direction === 'send' ? 'Mandando' : 'Trazendo',
    asking: 'Mandando',
    done: t.direction === 'send' ? 'Mandado' : 'Trazido',
    failed: t.direction === 'send' ? 'Não foi' : 'Não veio',
    canceled: 'Cancelado',
  }[t.state];
  if (t.state === 'asking') return `“${t.exists}” já existe lá. Trocar?`;
  if (t.state === 'failed') return `${verb}: ${t.name}. ${t.error}`;
  if (t.state === 'moving' && t.total > 0) {
    return `${verb}: ${t.name}, ${size(t.moved)} de ${size(t.total)}`;
  }
  const same = t.state === 'done' && t.skipped > 0;
  if (same && t.moved === 0) return `${t.name}: já estava lá`;
  return `${verb}: ${t.name}${same ? ` (${t.skipped} como ${t.skipped === 1 ? 'estava' : 'estavam'})` : ''}`;
}

/** Hoje, basta a hora: é o que se procura num registro que está sendo escrito agora. */
export function when(seconds: bigint, now = new Date()): string {
  if (seconds <= 0n) return '';
  const date = new Date(Number(seconds) * 1000);
  const time = date.toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' });
  return date.toDateString() === now.toDateString()
    ? `hoje, ${time}`
    : `${date.toLocaleDateString('pt-BR')} ${time}`;
}

function make(tag: string, className = ''): HTMLElement {
  const element = document.createElement(tag);
  if (className) element.className = className;
  return element;
}

function action(label: string, name: IconName, onClick: () => void): HTMLButtonElement {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'square';
  button.ariaLabel = label;
  button.title = label;
  button.append(icon(name));
  button.onclick = onClick;
  return button;
}
