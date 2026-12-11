import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      '@': decodeURIComponent(new URL('./src', import.meta.url).pathname),
      // GPL-3.0 polyfill pulled in by JASSUB: replaced by an empty module (see the file).
      'rvfc-polyfill': decodeURIComponent(
        new URL('./src/lib/empty-module.ts', import.meta.url).pathname,
      ),
    },
  },
  // JASSUB finds its worker, WebAssembly and default font with `new URL(…, import.meta.url)`:
  // pre-bundling would move it away from those files in dev.
  optimizeDeps: {
    exclude: ['jassub'],
  },
  server: {
    port: 5173,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:8096',
        changeOrigin: true,
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
  },
});
