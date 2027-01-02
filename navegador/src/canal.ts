export class Silence extends Error {
  constructor() {
    super('O computador não respondeu.');
  }
}

/** Um WebSocket que se lê com `await`, na ordem em que chegou. */
export class Channel {
  private readonly queue: Uint8Array[] = [];
  private waiting?: { resolve: (data: Uint8Array) => void; reject: (error: Error) => void };
  private failure?: Error;
  onMessage?: (data: Uint8Array) => void;
  onClose?: () => void;

  private constructor(private readonly socket: WebSocket) {
    socket.binaryType = 'arraybuffer';
    socket.onmessage = (event) => {
      if (!(event.data instanceof ArrayBuffer)) return;
      const data = new Uint8Array(event.data);
      if (this.onMessage) this.onMessage(data);
      else if (this.waiting) {
        this.waiting.resolve(data);
        this.waiting = undefined;
      } else this.queue.push(data);
    };
    socket.onclose = () => {
      this.failure = new Error('A conexão caiu.');
      this.waiting?.reject(this.failure);
      this.waiting = undefined;
      this.onClose?.();
    };
  }

  static open(url: string, timeout: number): Promise<Channel> {
    return new Promise((resolve, reject) => {
      const socket = new WebSocket(url);
      const channel = new Channel(socket);
      const fail = () => {
        socket.close();
        reject(new Error('Sem conexão com o servidor.'));
      };
      const timer = setTimeout(fail, timeout);
      socket.onerror = () => {
        clearTimeout(timer);
        fail();
      };
      socket.onopen = () => {
        clearTimeout(timer);
        socket.onerror = null;
        resolve(channel);
      };
    });
  }

  send(data: Uint8Array) {
    if (this.socket.readyState === WebSocket.OPEN) this.socket.send(data as Uint8Array<ArrayBuffer>);
  }

  get isOpen() {
    return this.socket.readyState === WebSocket.OPEN;
  }

  /** Quanto ainda não saiu daqui. */
  get pending() {
    return this.socket.bufferedAmount;
  }

  next(timeout: number): Promise<Uint8Array> {
    const first = this.queue.shift();
    if (first) return Promise.resolve(first);
    if (this.failure) return Promise.reject(this.failure);
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.waiting = undefined;
        reject(new Silence());
      }, timeout);
      this.waiting = {
        resolve: (data) => {
          clearTimeout(timer);
          resolve(data);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      };
    });
  }

  /** Daqui em diante cada mensagem vai direto, começando pelas que já esperavam. */
  listen(onMessage: (data: Uint8Array) => void) {
    this.onMessage = onMessage;
    for (const data of this.queue.splice(0)) onMessage(data);
  }

  close() {
    this.onClose = undefined;
    this.socket.close();
  }
}
