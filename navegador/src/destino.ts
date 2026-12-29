import { safeParts } from './caminho';
import type { Destination } from './transferencia';

/** O navegador guarda pedaços grandes em disco, mas junta tudo antes de entregar. */
export const MAX_DOWNLOAD = 4 * 1024 ** 3;

/** Um arquivo, para a pasta de downloads. */
export function asDownload(): Destination {
  let name = '';
  let parts: Blob[] = [];
  return {
    async open(next) {
      name = safeParts(next).at(-1) as string;
      parts = [];
    },
    async write(data) {
      parts.push(new Blob([data as Uint8Array<ArrayBuffer>]));
    },
    async close() {
      if (!name) return;
      const url = URL.createObjectURL(new Blob(parts));
      const link = document.createElement('a');
      link.href = url;
      link.download = name;
      link.click();
      parts = [];
      name = '';
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
    },
    async abort() {
      parts = [];
      name = '';
    },
  };
}

type PickFolder = (options: object) => Promise<FileSystemDirectoryHandle>;
const picker = () => (window as { showDirectoryPicker?: PickFolder }).showDirectoryPicker;

export const canTakeFolders = () => picker() !== undefined;

/** Uma pasta inteira, para dentro de uma que a pessoa escolhe. Nulo se ela desistiu. */
export async function asFolder(name: string): Promise<Destination | null> {
  let chosen: FileSystemDirectoryHandle;
  try {
    chosen = await (picker() as PickFolder)({ mode: 'readwrite' });
  } catch {
    return null;
  }
  const top = await chosen.getDirectoryHandle(safeParts(name).at(-1) as string, { create: true });
  let file: FileSystemWritableFileStream | undefined;
  return {
    async open(next) {
      const parts = safeParts(next);
      let folder = top;
      for (const part of parts.slice(0, -1)) {
        folder = await folder.getDirectoryHandle(part, { create: true });
      }
      const handle = await folder.getFileHandle(parts.at(-1) as string, { create: true });
      file = await handle.createWritable();
    },
    async write(data) {
      await file?.write(data as Uint8Array<ArrayBuffer>);
    },
    async close() {
      await file?.close();
      file = undefined;
    },
    async abort() {
      await file?.abort();
      file = undefined;
    },
  };
}
