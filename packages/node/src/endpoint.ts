import type { ChildProcess } from 'node:child_process';
import fs from 'node:fs';

const LINE = /PLAYWRIGHT_WEBVIEW_ENDPOINT=(ws:\/\/\S+)/;

/**
 * Waits for the endpoint line on the child's stdout, or for the endpoint file when `file` is given.
 * Rejects when the child exits first or the timeout passes.
 */
export function readEndpoint(child: ChildProcess, opts: { timeout?: number; file?: string } = {}): Promise<string> {
  const timeout = opts.timeout ?? 30_000;
  return new Promise((resolve, reject) => {
    let buf = '';
    let done = false;
    const finish = (err: Error | null, value?: string) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      clearInterval(poll);
      child.stdout?.off('data', onData);
      child.off('exit', onExit);
      err ? reject(err) : resolve(value!);
    };
    const onData = (d: Buffer) => {
      buf += d.toString();
      const m = LINE.exec(buf);
      if (m) finish(null, m[1]);
      else if (buf.length > 65536) buf = buf.slice(-1024);
    };
    const onExit = (code: number | null, signal: string | null) =>
      finish(new Error(`the app exited (${signal ?? 'code ' + code}) before printing PLAYWRIGHT_WEBVIEW_ENDPOINT. Was it built with the playwright-webview "automation" feature?`));
    const timer = setTimeout(
      () => finish(new Error(`no PLAYWRIGHT_WEBVIEW_ENDPOINT from the app within ${timeout} ms. Check that it calls playwright_webview::attach().`)),
      timeout,
    );
    const poll = setInterval(() => {
      if (!opts.file) return;
      try {
        const m = LINE.exec(fs.readFileSync(opts.file, 'utf8'));
        if (m) finish(null, m[1]);
      } catch {}
    }, 50);
    child.stdout?.on('data', onData);
    child.on('exit', onExit);
  });
}
