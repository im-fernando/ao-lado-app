import { type IconName, icon } from './icones';

export type Action = {
  id: string;
  label: string;
  icon: IconName;
  onTap?: () => void;
  /** Abre um painel em vez de agir na hora. */
  panel?: () => HTMLElement;
  active?: boolean;
  danger?: boolean;
  /** Mensagens por ler. */
  badge?: number;
};

/** Parada, a lingueta da tela cheia encolhe para não tapar o alto da tela de lá. */
const REST = 3_000;

/**
 * Os botões do acesso: embaixo da imagem, ou numa lingueta no alto em tela cheia. Os dois mostram as
 * mesmas ações, e um painel aberto por vez.
 */
export class Bar {
  private open?: string;
  private actions: Action[] = [];
  private title = '';
  private resting = 0;

  constructor(
    private readonly parts: {
      bar: HTMLElement;
      /** A lingueta. */
      tab: HTMLElement;
      sheet: HTMLElement;
    },
    private readonly events: { onExitFull: () => void; onClose: () => void },
  ) {
    const { tab, sheet } = parts;
    tab.addEventListener('pointerenter', () => this.wake());
    tab.addEventListener('pointerdown', () => this.wake());
    tab.addEventListener('focusin', () => this.wake());
    tab.addEventListener('pointerleave', () => this.restLater());
    // Clique fora fecha, e não chega ao computador de lá.
    sheet.addEventListener('pointerdown', (event) => {
      if (event.target === sheet) this.close();
    });
    window.addEventListener(
      'keydown',
      (event) => {
        if (event.key !== 'Escape' || !this.open) return;
        event.stopPropagation();
        event.preventDefault();
        this.close();
      },
      true,
    );
  }

  show(actions: Action[], title: string) {
    this.actions = actions;
    this.title = title;
    this.paint();
    if (this.open) this.paintPanel();
  }

  close() {
    if (!this.open) return;
    this.open = undefined;
    this.paint();
    this.paintPanel();
    this.events.onClose();
  }

  get isOpen() {
    return this.open;
  }

  toggle(id: string) {
    if (this.open === id) return this.close();
    this.open = id;
    this.paint();
    this.paintPanel();
    this.parts.sheet.querySelector<HTMLElement>('input, textarea, button')?.focus();
  }

  reopen(id: string) {
    this.parts.sheet.replaceChildren();
    this.open = undefined;
    this.toggle(id);
  }

  private press(action: Action) {
    if (action.panel) return this.toggle(action.id);
    if (this.open) this.close();
    action.onTap?.();
  }

  private button(action: Action, small: boolean): HTMLElement {
    const button = document.createElement('button');
    button.type = 'button';
    button.id = small ? '' : action.id;
    button.classList.toggle('danger', action.danger === true);
    const selected = this.open ? this.open === action.id : action.active === true;
    button.ariaPressed = String(selected);
    const picture = icon(action.icon);
    if (action.badge) {
      const badge = document.createElement('b');
      badge.textContent = String(action.badge);
      picture.append(badge);
    }
    button.append(picture);
    if (small) button.title = button.ariaLabel = action.label;
    else button.append(action.label);
    if (action.badge) button.ariaLabel = `${action.label}, ${action.badge} por ler`;
    button.onclick = () => this.press(action);
    return button;
  }

  private paint() {
    const focused = document.activeElement?.id;
    this.parts.bar.replaceChildren(...this.actions.map((action) => this.button(action, false)));
    if (focused) this.parts.bar.querySelector<HTMLElement>(`#${CSS.escape(focused)}`)?.focus();
    const name = document.createElement('span');
    name.textContent = this.title;
    const exit = document.createElement('button');
    exit.type = 'button';
    exit.append(icon('exit'), 'Sair da tela cheia');
    exit.onclick = () => {
      this.close();
      this.events.onExitFull();
    };
    const small = this.actions.filter((a) => a.id !== 'full').map((a) => this.button(a, true));
    this.parts.tab.replaceChildren(name, ...small, exit);
  }

  private paintPanel() {
    const action = this.actions.find((a) => a.id === this.open && a.panel);
    const { sheet } = this.parts;
    // Chegou mensagem no meio da frase: o que se escrevia continua ali.
    const typing = sheet.querySelector<HTMLInputElement>('form input');
    const before = typing && { text: typing.value, focused: document.activeElement === typing };
    sheet.hidden = !action;
    sheet.replaceChildren(...(action?.panel ? [action.panel()] : []));
    const now = sheet.querySelector<HTMLInputElement>('form input');
    if (now && before) {
      now.value = before.text;
      if (before.focused) now.focus();
    }
    if (!action) this.restLater();
  }

  /** Entrou em tela cheia: mostra a lingueta um instante, para se saber onde ela está. */
  wake() {
    clearTimeout(this.resting);
    this.parts.tab.classList.remove('resting');
    this.restLater();
  }

  private restLater() {
    clearTimeout(this.resting);
    this.resting = window.setTimeout(() => {
      const { tab } = this.parts;
      if (!this.open && !tab.matches(':hover, :focus-within')) tab.classList.add('resting');
    }, REST);
  }
}
