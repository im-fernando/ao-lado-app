# Ao Lado, o app

Acesso remoto para equipes de suporte. É uma versão modificada do [RustDesk](https://github.com/rustdesk/rustdesk) 1.5.5,
mudada a partir de 28/12/2026, sob a mesma licença: [AGPL-3.0](LICENCE). Não é o RustDesk nem é feito por quem o faz.

O servidor (contas, computadores, senhas e histórico) é outro programa, em outro repositório. Os dois só conversam por HTTP.

## O que muda em relação ao RustDesk

Num computador **registrado**, a única entrada é um passe assinado pelo servidor, que vale 60 segundos, um uso e um
computador. O computador confere sozinho e só libera o que o passe diz. Senha, clique em "aceitar" e troca de lado deixam
de abrir. Sem registro, funciona como o RustDesk.

```
rustdesk.exe --registrar https://endereco-do-servidor CODIGO
```

O código sai do site, em Adicionar computador. O comando pede o programa instalado e um terminal de administrador.

## Onde fica cada coisa

- `libs/ao_lado`: as regras, sem depender do RustDesk. `cargo test` roda em segundos.
- `src/ao_lado.rs`: a ponte com o motor.
- `src/server/connection.rs`: onde a entrada é conferida. Procure por `ao_lado`.

## Gerar o programa

Pelo GitHub, em Actions, "Programa do Windows". Só roda quando pedido.
