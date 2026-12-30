import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [react()],
  test: {
    environment: 'jsdom',
    // 关掉 Node >= 25 默认挂在 globalThis 上的 Web Storage（本机 Node 26），避免遮蔽 jsdom 实现
    pool: 'forks',
    execArgv: ['--no-experimental-webstorage'],
    setupFiles: ['./src/test/setup.ts'],
  },
});
