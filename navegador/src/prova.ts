// A página da prova: os dados do acesso vêm da própria aba, e não do endereço.
import { control } from './entrada';
import { Session } from './sessao';

const canvas = document.querySelector('canvas') as HTMLCanvasElement;
const state = document.querySelector('#estado') as HTMLElement;
const { server, entry } = JSON.parse(sessionStorage.getItem('prova') ?? '{}');
const session = new Session(canvas, {
  onReady: (peer) => {
    state.textContent = `${peer.hostname} · ${peer.platform}`;
    control(session, canvas);
    canvas.focus();
  },
  onEnd: (reason) => {
    state.textContent = reason;
  },
});
session.open(server, entry).catch((error: Error) => {
  state.textContent = error.message;
});
Object.assign(window, { session });
