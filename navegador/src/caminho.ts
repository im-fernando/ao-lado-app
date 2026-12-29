/** Caminhos do computador de lá, que pode ser Windows ou não. `/` no Windows é a lista de discos. */
export class Paths {
  private readonly windows: boolean;

  constructor(platform: string) {
    this.windows = platform === 'Windows';
  }

  join(folder: string, name: string): string {
    if (!this.windows) return `${folder.replace(/\/$/, '')}/${name}`;
    if (folder === '/') return `${name}\\`;
    return `${folder.replace(/\\$/, '')}\\${name}`;
  }

  /** Nulo na raiz. */
  parent(folder: string): string | null {
    if (folder === '/') return null;
    const clean = folder.replace(/[\\/]+$/, '');
    if (this.windows) {
      const at = clean.lastIndexOf('\\');
      if (at < 0) return '/';
      return at === 2 ? clean.slice(0, 3) : clean.slice(0, at);
    }
    return clean.slice(0, clean.lastIndexOf('/')) || '/';
  }

  /** O que se lê no título: a última pasta, e não o caminho todo. */
  name(folder: string): string {
    if (folder === '/') return this.windows ? 'Discos' : 'Raiz';
    return (
      folder
        .replace(/[\\/]+$/, '')
        .split(/[\\/]/)
        .at(-1) ?? folder
    );
  }
}

/**
 * Os pedaços de um nome que veio de lá, para gravar aqui. Lança no que sairia da pasta escolhida:
 * a lista vem de outra máquina.
 */
export function safeParts(name: string): string[] {
  const parts = name.split(/[\\/]/).filter(Boolean);
  if (parts.length === 0 || parts.some((p) => p === '.' || p === '..' || p.includes(':'))) {
    throw new Error('O computador mandou um nome de arquivo que não dá para gravar.');
  }
  return parts;
}
