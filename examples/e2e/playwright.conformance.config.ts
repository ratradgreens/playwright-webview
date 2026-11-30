// Used by scripts/conformance.sh: the normal config plus a JSON report at a fixed path.
import { defineConfig } from '@playwright/test';
import base from './playwright.config';

export default defineConfig({
  ...base,
  reporter: [['line'], ['json', { outputFile: '../../.playwright-webview/conformance.json' }]],
});
