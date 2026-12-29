import { defineConfig } from 'vite';

export default defineConfig({
  base: '/acesso/',
  server: { port: 5180 },
  // Fonte embutida no CSS viraria `data:`, que a política da página recusa.
  build: { assetsInlineLimit: 0 },
});
