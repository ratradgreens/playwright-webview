import { load as doc } from '#lib/docs.js';
export const load = async () => ({ content: (await doc('README.md'))! });
