# Contexto: a raiz do repositório, porque a definição do protocolo é a do app.
FROM node:24-alpine AS build
WORKDIR /repo/navegador
COPY navegador/package.json navegador/package-lock.json ./
RUN npm ci
COPY libs/base/protos /repo/libs/base/protos
COPY libs/hbb_common/protos /repo/libs/hbb_common/protos
COPY navegador ./
# A chave pública do servidor de conexão, a mesma que vai no app.
ARG VITE_AO_LADO_KEY
# O commit de onde sai esta imagem: a página leva ao código dele.
ARG VITE_AO_LADO_COMMIT
RUN test -n "$VITE_AO_LADO_KEY" && test -n "$VITE_AO_LADO_COMMIT" && npm run build

FROM nginx:1.27-alpine
COPY navegador/nginx.conf /etc/nginx/conf.d/default.conf
COPY navegador/ws.conf /etc/nginx/ws.conf
COPY --from=build /repo/navegador/dist /usr/share/nginx/html/acesso
HEALTHCHECK --interval=30s --timeout=5s --retries=3 \
  CMD wget -q -O /dev/null http://127.0.0.1/acesso/ || exit 1
