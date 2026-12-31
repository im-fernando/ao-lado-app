/** O motor fala inglês; o que é nosso já vem em português. */
const KNOWN: [RegExp, string][] = [
  [/closed manually|kicked/i, 'Quem está no computador encerrou o acesso.'],
  [/timeout/i, 'O computador parou de responder.'],
  [/no displays/i, 'O computador está sem monitor.'],
  [/not allowed/i, 'O computador não deixou entrar.'],
  [/wayland/i, 'Este computador usa um modo de tela que o acesso ainda não alcança (Wayland).'],
];

/** O que o servidor diz de quem não está lá: desligado, reiniciando ou sem internet. */
export const AWAY = 'O computador está desligado ou sem internet.';
export const isAway = (reason: string) => reason === AWAY;

export function reasonInPortuguese(reason: string): string {
  return KNOWN.find(([pattern]) => pattern.test(reason))?.[1] ?? (reason || 'O acesso terminou.');
}
