// A small test harness for running the in-page script's DOM tests inside a real webview page.
export type Result = { name: string; ok: boolean; error?: string };
const cases: { name: string; fn: () => void }[] = [];

export function test(name: string, fn: () => void) {
  cases.push({ name, fn });
}

/** Replaces the body with the given markup; every test starts with its own. */
export function html(markup: string) {
  document.body.innerHTML = markup;
}

export function eq(actual: unknown, expected: unknown, what = 'value') {
  const a = JSON.stringify(actual), e = JSON.stringify(expected);
  if (a !== e) throw new Error(`${what}: expected ${e}, got ${a}`);
}

export function run(): Result[] {
  return cases.map(({ name, fn }) => {
    try {
      fn();
      return { name, ok: true };
    } catch (e) {
      return { name, ok: false, error: e instanceof Error ? e.message : String(e) };
    }
  });
}
