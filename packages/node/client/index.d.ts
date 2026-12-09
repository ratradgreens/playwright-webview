// Types for playwright-webview/client: Playwright's own client running in a browser or webview.
import type { Browser, BrowserContext, Page } from 'playwright-core';

/** Carries protocol messages (JSON strings) between the client and the agent. */
export interface Transport {
  send(message: string): void;
  /** Set by `connectTransport`: call it for each message from the agent. */
  onmessage?: (message: string) => void;
  /** Set by `connectTransport`: call it once when the agent goes away. */
  onclose?: (reason?: string) => void;
  close?(): void;
}

export interface Connected {
  browser: Browser;
  context: BrowserContext;
  /** The first page (the webview the agent was attached to). */
  page: Page;
  close(): Promise<void>;
}

/** Connects Playwright's client to an agent over `transport` (Tauri IPC, postMessage, WebSocket...). */
export function connectTransport(transport: Transport, options?: { timeout?: number }): Promise<Connected>;
