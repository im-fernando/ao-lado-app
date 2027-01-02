import arrow from 'lucide-static/icons/arrow-up-right.svg?raw';
import box from 'lucide-static/icons/square.svg?raw';
import camera from 'lucide-static/icons/camera.svg?raw';
import chat from 'lucide-static/icons/message-square.svg?raw';
import circle from 'lucide-static/icons/circle.svg?raw';
import command from 'lucide-static/icons/command.svg?raw';
import control from 'lucide-static/icons/mouse-pointer-2.svg?raw';
import copy from 'lucide-static/icons/copy.svg?raw';
import cover from 'lucide-static/icons/square-dashed.svg?raw';
import download from 'lucide-static/icons/download.svg?raw';
import drive from 'lucide-static/icons/hard-drive.svg?raw';
import eraser from 'lucide-static/icons/eraser.svg?raw';
import exit from 'lucide-static/icons/minimize.svg?raw';
import eyeOff from 'lucide-static/icons/eye-off.svg?raw';
import eye from 'lucide-static/icons/eye.svg?raw';
import file from 'lucide-static/icons/file.svg?raw';
import folder from 'lucide-static/icons/folder.svg?raw';
import full from 'lucide-static/icons/maximize.svg?raw';
import highlight from 'lucide-static/icons/highlighter.svg?raw';
import keyboard from 'lucide-static/icons/keyboard.svg?raw';
import lock from 'lucide-static/icons/lock.svg?raw';
import monitor from 'lucide-static/icons/monitor.svg?raw';
import more from 'lucide-static/icons/ellipsis.svg?raw';
import number from 'lucide-static/icons/hash.svg?raw';
import pen from 'lucide-static/icons/pencil.svg?raw';
import plus from 'lucide-static/icons/folder-plus.svg?raw';
import phone from 'lucide-static/icons/phone.svg?raw';
import phoneOff from 'lucide-static/icons/phone-off.svg?raw';
import micOff from 'lucide-static/icons/mic-off.svg?raw';
import sound from 'lucide-static/icons/volume-2.svg?raw';
import power from 'lucide-static/icons/power.svg?raw';
import reload from 'lucide-static/icons/refresh-cw.svg?raw';
import send from 'lucide-static/icons/send.svg?raw';
import signal from 'lucide-static/icons/signal.svg?raw';
import size from 'lucide-static/icons/zoom-in.svg?raw';
import stop from 'lucide-static/icons/circle-stop.svg?raw';
import text from 'lucide-static/icons/type.svg?raw';
import trash from 'lucide-static/icons/trash-2.svg?raw';
import type from 'lucide-static/icons/clipboard-type.svg?raw';
import undo from 'lucide-static/icons/undo-2.svg?raw';
import up from 'lucide-static/icons/corner-left-up.svg?raw';
import video from 'lucide-static/icons/video.svg?raw';
import x from 'lucide-static/icons/x.svg?raw';

export const ICONS = {
  arrow,
  box,
  camera,
  chat,
  circle,
  command,
  control,
  copy,
  cover,
  download,
  drive,
  eraser,
  exit,
  eye,
  eyeOff,
  file,
  folder,
  full,
  highlight,
  keyboard,
  lock,
  monitor,
  more,
  number,
  pen,
  plus,
  phone,
  phoneOff,
  micOff,
  sound,
  power,
  reload,
  send,
  signal,
  size,
  stop,
  text,
  trash,
  type,
  undo,
  up,
  video,
  x,
};
export type IconName = keyof typeof ICONS;

/** O desenho é enfeite: quem lê a tela ouve a palavra do botão. */
export function icon(name: IconName): HTMLElement {
  const span = document.createElement('span');
  span.className = 'icon';
  span.ariaHidden = 'true';
  span.innerHTML = ICONS[name];
  return span;
}
