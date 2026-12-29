import arrow from 'lucide-static/icons/arrow-up-right.svg?raw';
import circle from 'lucide-static/icons/circle.svg?raw';
import x from 'lucide-static/icons/x.svg?raw';
import download from 'lucide-static/icons/download.svg?raw';
import eraser from 'lucide-static/icons/eraser.svg?raw';
import file from 'lucide-static/icons/file.svg?raw';
import folder from 'lucide-static/icons/folder.svg?raw';
import plus from 'lucide-static/icons/folder-plus.svg?raw';
import drive from 'lucide-static/icons/hard-drive.svg?raw';
import highlight from 'lucide-static/icons/highlighter.svg?raw';
import pen from 'lucide-static/icons/pencil.svg?raw';
import reload from 'lucide-static/icons/refresh-cw.svg?raw';
import box from 'lucide-static/icons/square.svg?raw';
import cover from 'lucide-static/icons/rectangle-horizontal.svg?raw';
import text from 'lucide-static/icons/type.svg?raw';
import trash from 'lucide-static/icons/trash-2.svg?raw';
import undo from 'lucide-static/icons/undo-2.svg?raw';
import up from 'lucide-static/icons/corner-left-up.svg?raw';
import number from 'lucide-static/icons/hash.svg?raw';

export const ICONS = {
  arrow,
  box,
  circle,
  cover,
  download,
  drive,
  eraser,
  file,
  folder,
  highlight,
  number,
  pen,
  plus,
  reload,
  text,
  trash,
  undo,
  up,
  x,
};

/** O desenho é enfeite: quem lê a tela ouve a palavra do botão. */
export function icon(name: keyof typeof ICONS): HTMLElement {
  const span = document.createElement('span');
  span.className = 'icon';
  span.ariaHidden = 'true';
  span.innerHTML = ICONS[name];
  return span;
}
