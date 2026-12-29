import type { Outgoing } from './transferencia';

export type Batch = { name: string; files: Outgoing[] };

/** O que soltaram aqui. Cada pasta vira uma ida só; os arquivos soltos vão juntos. */
export async function dropped(data: DataTransfer): Promise<Batch[]> {
  // Tudo de uma vez: depois do primeiro `await` o navegador esvazia a lista.
  const items = [...data.items].map((item) => item.webkitGetAsEntry() ?? item.getAsFile());
  const loose: Outgoing[] = [];
  const batches: Batch[] = [];
  for (const entry of items) {
    if (!entry) continue;
    // Nem todo navegador, nem todo programa de origem, entrega a entrada: aí vem só o arquivo.
    if (entry instanceof File) loose.push({ name: entry.name, file: entry });
    else if (entry.isDirectory) {
      const files = await inside(entry as FileSystemDirectoryEntry, entry.name);
      if (files.length > 0) batches.push({ name: entry.name, files });
    } else loose.push({ name: entry.name, file: await read(entry as FileSystemFileEntry) });
  }
  return [...together(loose), ...batches];
}

export function together(files: Outgoing[]): Batch[] {
  const [first] = files;
  if (!first) return [];
  return [{ name: files.length === 1 ? first.name : `${files.length} arquivos`, files }];
}

const read = (entry: FileSystemFileEntry) =>
  new Promise<File>((resolve, reject) => entry.file(resolve, reject));

async function inside(folder: FileSystemDirectoryEntry, path: string): Promise<Outgoing[]> {
  const reader = folder.createReader();
  const files: Outgoing[] = [];
  for (;;) {
    // Entrega de cem em cem, e o vazio é o fim.
    const some = await new Promise<FileSystemEntry[]>((ok, no) => reader.readEntries(ok, no));
    if (some.length === 0) return files;
    for (const entry of some) {
      const name = `${path}/${entry.name}`;
      if (entry.isDirectory) files.push(...(await inside(entry as FileSystemDirectoryEntry, name)));
      else files.push({ name, file: await read(entry as FileSystemFileEntry) });
    }
  }
}
