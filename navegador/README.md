# Entrar pelo navegador

A página que mostra o computador de lá num navegador, sem instalar nada. É servida em `/acesso/` na
mesma origem do site, que a abre dentro da página dele. As duas só trocam mensagens (`postMessage`):

| De | Mensagem | Quando |
|---|---|---|
| daqui | `{ type: 'ask', purpose, backup? }` | precisa de um passe: ao abrir, ao entrar de novo e quando a conexão cai. `backup`: o caminho normal acabou de falhar |
| do site | `{ type: 'enter', purpose, engineId, ticket, person, computer, capabilities, backup? }` | o passe, que vale por segundos. `backup` traz `{ code, identity }`: onde encontrar o computador no repasse, e a chave com que ele assina quem é |
| do site | `{ type: 'refused', purpose, message }` | a API não deixou |
| daqui | `{ type: 'leave' }` | a pessoa clicou em Sair |

`purpose` é `screen` ou `files`: a tela e os arquivos são conexões separadas, cada uma com o seu passe. Quem
só mexe com arquivos entra por `/acesso/#arquivos`.

Quem pode o quê não se decide aqui: o computador de lá confere o passe e recusa o resto.

## Quanto a entrada demorou

Cada passo deixa uma marca de tempo no navegador de quem entra, só com o nome do passo e a hora. Com a tela
aberta dentro do site, no console da página (F12):

```js
console.table(frames[0].tempos())
```

`ms` conta desde o pedido do passe, e `levou`, desde o passo anterior. "Chamou o computador" mais de uma vez
quer dizer que o chamado, que vai por UDP, se perdeu no caminho: o costume é uma vez só, atendida em menos de
meio segundo. Uma chamada só e muita demora até "atendeu" aponta para o computador ou a internet de lá. Entrar
de novo começa outra conta.

`npm run dev` abre em `http://localhost:5180/acesso/`. A chave pública do servidor de conexão entra na
geração, em `VITE_AO_LADO_KEY`.

Para gerar a imagem, da raiz do repositório:

```
docker build -f navegador/Dockerfile --build-arg VITE_AO_LADO_KEY=<chave pública> \
  --build-arg VITE_AO_LADO_COMMIT=$(git rev-parse HEAD) -t ao-lado-navegador .
```

O commit precisa estar no GitHub: é para ele que a página leva quem quer ver o código.

Ela espera em `/ponte` os soquetes `id.sock` e `relay.sock`, que levam às portas de navegador do
servidor de conexão (21118 e 21119).
