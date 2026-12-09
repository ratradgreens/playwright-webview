/**
 * Browser entry of playwright-webview's client: Playwright's own client (`Connection` and the object
 * model from microsoft/playwright `packages/playwright-core/src/client`) over any message transport.
 *
 * Built by `scripts/build-client.mjs` inside a microsoft/playwright checkout at the pinned tag; this
 * file is copied to `packages/playwright-client/src/pwwv-entry.ts` there, so the imports below are
 * relative to that tree.
 */
import { Connection } from '../../playwright-core/src/client/connection';

import type { Browser } from '../../playwright-core/src/client/browser';

/**
 * The `Buffer` the client uses (the `buffer` package). Pass one where Playwright's API takes a Buffer,
 * for example `multipart: { file: { name, mimeType, buffer: Buffer.from(bytes) } }`.
 */
export { Buffer } from 'buffer';

/** Carries protocol messages (JSON strings) between this client and the agent. */
export interface Transport {
  send(message: string): void;
  /** Set by `connect`: call it for each message from the agent. */
  onmessage?: (message: string) => void;
  /** Set by `connect`: call it once when the agent goes away. */
  onclose?: (reason?: string) => void;
  close?(): void;
}

export async function connectTransport(transport: Transport, options: { timeout?: number } = {}) {
  const connection = new Connection();
  connection.onmessage = (message: object) => transport.send(JSON.stringify(message));
  transport.onmessage = (message: string) => connection.dispatch(JSON.parse(message));
  transport.onclose = (reason?: string) => connection.close(reason ? new Error(reason) : undefined);
  const timeout = options.timeout ?? 30_000;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const playwright = await Promise.race([
    connection.initializePlaywright(),
    new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error(`playwright-webview: no answer from the agent in ${timeout} ms`)), timeout);
    }),
  ]).finally(() => clearTimeout(timer));
  const browser: Browser = playwright._preLaunchedBrowser();
  const context = browser.contexts()[0];
  const page = context.pages()[0];
  return {
    playwright,
    browser,
    context,
    page,
    async close() {
      connection.close();
      transport.close?.();
    },
  };
}
