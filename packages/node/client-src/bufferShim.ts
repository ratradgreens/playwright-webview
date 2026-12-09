// Injected (esbuild `inject`) as the `Buffer` global in the browser build. Playwright's client uses
// Buffer for binary protocol fields (route bodies, screenshots, files); upstream's browser build
// expects the host page to provide it.
export { Buffer } from 'buffer';
