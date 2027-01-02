/**
 * Quanto cada passo da entrada levou, para medir num posto de verdade. Só o nome do passo e a hora: nada de
 * quem entra nem de onde. No console da página do acesso: `frames[0].tempos()`.
 */
const STEPS = {
  asked: 'pediu o passe',
  granted: 'chegou o passe',
  server: 'falou com o servidor',
  call: 'chamou o computador',
  answered: 'o computador atendeu',
  relay: 'abriu o repasse',
  identified: 'o computador provou quem é',
  inside: 'o passe foi aceito',
  picture: 'primeira imagem',
} as const;
export type Step = keyof typeof STEPS;

const PREFIX = 'ao-lado:';

/** Outra entrada: a conta começa do zero. */
export function restart() {
  for (const step of Object.keys(STEPS)) performance.clearMarks(PREFIX + step);
  mark('asked');
}

export const mark = (step: Step) => void performance.mark(PREFIX + step);

/** Um passo repetido aparece tantas vezes quantas aconteceu: cada chamada a mais é uma que se perdeu. */
export function times() {
  const marks = performance.getEntriesByType('mark').filter((m) => m.name.startsWith(PREFIX));
  const start = marks[0]?.startTime ?? 0;
  return marks.map((m, i) => ({
    passo: STEPS[m.name.slice(PREFIX.length) as Step],
    ms: Math.round(m.startTime - start),
    levou: Math.round(m.startTime - (marks[i - 1]?.startTime ?? start)),
  }));
}
