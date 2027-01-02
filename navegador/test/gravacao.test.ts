// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

import { canRecord, Recording } from '../src/gravacao';
import { moment } from '../src/texto';

class FakeRecorder {
  static supported = ['video/mp4;codecs=avc1.640034', 'video/webm'];
  static isTypeSupported = (type: string) => FakeRecorder.supported.includes(type);
  static last: FakeRecorder;
  ondataavailable?: (event: { data: Blob }) => void;
  onstop?: () => void;
  onerror?: () => void;
  stream = { getTracks: () => [] };
  constructor() {
    FakeRecorder.last = this;
  }
  start = vi.fn();
  give(text: string) {
    this.ondataavailable?.({ data: new Blob([text]) });
  }
  stop() {
    this.give('fim');
    this.onstop?.();
  }
}

const drawImage = vi.fn();
const fillRect = vi.fn();
const events = { onChange: vi.fn(), onTell: vi.fn(), onCut: vi.fn(), onProblem: vi.fn() };
const writer = { write: vi.fn(async (_: Blob) => {}), close: vi.fn(async () => {}) };
const file = { createWritable: vi.fn(async () => writer), remove: vi.fn(async () => {}) };
const picker = vi.fn(async (_: { suggestedName: string }) => file);
let screen: HTMLCanvasElement;
let recording: Recording;

beforeEach(() => {
  vi.resetAllMocks();
  vi.useFakeTimers({ now: new Date(2026, 11, 31, 9, 5) });
  writer.write.mockResolvedValue();
  writer.close.mockResolvedValue();
  file.createWritable.mockResolvedValue(writer);
  file.remove.mockResolvedValue();
  picker.mockResolvedValue(file);
  FakeRecorder.supported = ['video/mp4;codecs=avc1.640034', 'video/webm'];
  vi.stubGlobal('MediaRecorder', FakeRecorder);
  vi.stubGlobal('showSaveFilePicker', picker);
  HTMLCanvasElement.prototype.getContext = (() => ({ drawImage, fillRect })) as never;
  HTMLCanvasElement.prototype.captureStream = (() => ({})) as never;
  screen = Object.assign(document.createElement('canvas'), { width: 1921, height: 1080 });
  recording = new Recording(screen, events);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
const stop = async (why?: string) => {
  const done = recording.stop(why);
  await vi.advanceTimersByTimeAsync(300);
  await done;
};

it('escreve no arquivo escolhido enquanto grava, e conta ao outro lado', async () => {
  await recording.start();
  expect(picker.mock.calls[0]?.[0].suggestedName).toBe('Acesso 2026-12-31 09h05.mp4');
  expect(events.onTell.mock.calls).toEqual([[true]]);
  FakeRecorder.last.give('um');
  expect(recording.isOnlyInMemory).toBe(false);
  expect(writer.write).toHaveBeenCalledTimes(1);
  await stop();
  expect(writer.write).toHaveBeenCalledTimes(2);
  expect(writer.close).toHaveBeenCalledOnce();
  expect(events.onTell.mock.calls).toEqual([[true], [false]]);
  expect(recording.state).toBe('saved');
  expect(events.onCut).not.toHaveBeenCalled();
});

it('desistir de salvar não grava nem reclama', async () => {
  picker.mockRejectedValue(new DOMException('', 'AbortError'));
  await recording.start();
  expect(recording.state).toBe('idle');
  expect(events.onTell).not.toHaveBeenCalled();
  expect(events.onProblem).not.toHaveBeenCalled();
});

it('o acesso cai com a janela de salvar aberta: não grava nem deixa arquivo vazio', async () => {
  let choose = (_: typeof file) => {};
  picker.mockReturnValue(new Promise((resolve) => (choose = resolve)));
  const started = recording.start();
  void recording.stop('caiu');
  choose(file);
  await started;
  expect(file.remove).toHaveBeenCalledOnce();
  expect(events.onTell).not.toHaveBeenCalled();
  expect(recording.state).toBe('idle');
});

it('sem a janela de salvar, baixa tudo no fim', async () => {
  vi.stubGlobal('showSaveFilePicker', undefined);
  URL.createObjectURL = vi.fn(() => 'blob:x');
  URL.revokeObjectURL = vi.fn();
  const names: string[] = [];
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
    this: HTMLAnchorElement,
  ) {
    names.push(this.download);
  });
  FakeRecorder.supported = ['video/webm'];
  await recording.start();
  FakeRecorder.last.give('um');
  expect(recording.isOnlyInMemory).toBe(true);
  await stop();
  expect(recording.isOnlyInMemory).toBe(false);
  expect(names).toEqual(['Acesso 2026-12-31 09h05.webm']);
  expect((vi.mocked(URL.createObjectURL).mock.calls[0]?.[0] as Blob).size).toBe(5);
});

it('a imagem muda de tamanho e o vídeo não: entra encaixada', async () => {
  await recording.start();
  // O MP4 não aceita lado ímpar, e a imagem continua ponto a ponto.
  expect(drawImage.mock.lastCall?.slice(1)).toEqual([0, 0, 1921, 1080]);
  Object.assign(screen, { width: 1280, height: 1024 });
  recording.touch();
  await vi.advanceTimersByTimeAsync(100);
  expect(drawImage.mock.lastCall?.slice(1)).toEqual([286, 0, 1350, 1080]);
  expect(fillRect).toHaveBeenLastCalledWith(0, 0, 1922, 1080);
});

it('tela parada continua contando, e tela agitada não passa de 15 por segundo', async () => {
  await recording.start();
  drawImage.mockClear();
  await vi.advanceTimersByTimeAsync(5_000);
  expect(drawImage).toHaveBeenCalledTimes(5);
  drawImage.mockClear();
  for (let i = 0; i < 100; i++) {
    recording.touch();
    await vi.advanceTimersByTimeAsync(10);
  }
  expect(drawImage.mock.calls.length).toBeGreaterThan(12);
  expect(drawImage.mock.calls.length).toBeLessThanOrEqual(16);
});

it('parou sozinha: diz por quê só depois de salvar', async () => {
  await recording.start();
  const done = recording.stop('Caiu.');
  expect(events.onCut).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(300);
  await done;
  expect(events.onCut).toHaveBeenCalledExactlyOnceWith('Caiu.');
});

it('disco cheio para e avisa, sem dizer que salvou', async () => {
  await recording.start();
  writer.write.mockRejectedValue(new Error('cheio'));
  writer.close.mockRejectedValue(new Error('cheio'));
  FakeRecorder.last.give('um');
  await vi.advanceTimersByTimeAsync(300);
  expect(events.onTell).toHaveBeenLastCalledWith(false);
  expect(events.onProblem).toHaveBeenCalledOnce();
  expect(recording.state).toBe('idle');
});

it('a página some: fecha o arquivo na hora', async () => {
  await recording.start();
  void recording.stop();
  recording.abandon();
  expect(writer.close).toHaveBeenCalledOnce();
});

it('navegador sem gravador não oferece', () => {
  FakeRecorder.supported = [];
  expect(canRecord()).toBe(false);
});

it('o nome leva dia e hora com dois dígitos', () => {
  expect(moment(new Date(2026, 0, 2, 3, 4))).toBe('2026-01-02 03h04');
});
