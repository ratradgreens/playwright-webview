import { defineConfig } from 'tsdown';

export default defineConfig({
  entry: { index: 'src/index.ts', test: 'src/test.ts', native: 'src/native.ts', cli: 'src/cli.ts' },
  format: ['esm', 'cjs'],
  dts: true,
  platform: 'node',
  target: 'node20',
  shims: true,
  clean: true,
  minify: false,
  external: ['playwright-core', '@playwright/test', /^@ratradgreens\//],
});
