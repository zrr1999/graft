import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { build } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { JSDOM } from 'jsdom';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = fs.mkdtempSync(path.join(os.tmpdir(), 'graft-web-smoke-'));
const entryFile = path.join(out, 'entry.js');
fs.writeFileSync(
  entryFile,
  `export { mount, flushSync } from 'svelte';\nexport { default as App } from ${JSON.stringify(path.join(root, 'src/App.svelte'))};\n`,
);

await build({
  root,
  configFile: false,
  logLevel: 'error',
  plugins: [svelte()],
  build: {
    outDir: out,
    emptyOutDir: false,
    minify: false,
    lib: {
      entry: entryFile,
      formats: ['es'],
      fileName: () => 'smoke.mjs',
    },
    rollupOptions: {
      output: { inlineDynamicImports: true },
    },
  },
});

const distHtml = path.join(root, 'dist/index.html');
if (!fs.existsSync(distHtml)) {
  throw new Error('web/dist/index.html missing; run npm run build first');
}
const htmlContent = fs.readFileSync(distHtml, 'utf8');
if (!htmlContent.includes('data-graft-ui="svelte"')) {
  throw new Error('dist/index.html missing data-graft-ui="svelte"');
}

const sampleGraph = {
  schema: 1,
  generated_at: '2026-12-24T12:00:00Z',
  repo_root: '/repo',
  base_ref: 'origin/main',
  base_sha: '0123456789abcdef',
  title: 'Smoke Graph',
  stages: [
    { id: 'l1', title: 'L1', sub: 'Base', preview: false },
    { id: 'l2', title: 'L2', sub: 'Merge', preview: false },
  ],
  tracks: [
    { id: 'core', label: 'Core Lane', short: 'Core', kind: 'lane', sub: 'Main' },
    { id: 'fast', label: 'Zero-Conflict', short: 'Fast', kind: 'strip', sub: 'Independent' },
  ],
  nodes: [
    { id: 'a', title: 'Alpha', track: 'core', stage: 'l1', status: 'merged', branch: 'feat/a', ahead: 0, dirty_files: 0, merged_into_base: true, diff: { files: 1, insertions: 5, deletions: 1 }, deps: [], summary: 'ok', order_note: '' },
    { id: 'b', title: 'Beta', track: 'core', stage: 'l2', status: 'cr', branch: 'feat/b', sha: 'abcdef1234', mergeable_to_base: true, ahead: 1, dirty_files: 0, merged_into_base: false, diff: { files: 2, insertions: 10, deletions: 2 }, deps: ['a'], summary: 'wait', order_note: '' },
    { id: 'c', title: 'Gamma', track: 'fast', status: 'local', branch: 'feat/c', sha: '9876543210', mergeable_to_base: true, ahead: 1, dirty_files: 1, merged_into_base: false, diff: { files: 1, insertions: 3, deletions: 0 }, deps: [], summary: 'fast', order_note: '' },
  ],
  overlaps: [
    { a: 'b', b: 'c', count: 1, files: ['shared.rs'], conflict: true, conflict_files: ['shared.rs'], graph: true },
  ],
  counts: { total: 3, merged: 1, cr: 1, local: 1, preview: 0, plan: 0, conflict_pairs: 1, ready_zero_conflict: 0 },
  provider_status: { kind: 'none', stale: false, warnings: [] },
  layout: {
    width: 640,
    height: 220,
    pipe_bottom: 190,
    columns: [
      { id: 'l1', x: 16, w: 246, title: 'L1', sub: 'Base', preview: false },
      { id: 'l2', x: 318, w: 246, title: 'L2', sub: 'Merge', preview: false },
    ],
    col_guides: [290],
    lanes: [{ id: 'core', label: 'Core Lane', kind: 'lane', sub: 'Main', top: 58, height: 110, bottom: 168, body_top: 88, rows: 1 }],
    bands: [],
    nodes: {
      a: { id: 'a', track: 'core', col: 0, row: 0, x: 16, y: 88, w: 246, h: 62 },
      b: { id: 'b', track: 'core', col: 1, row: 0, x: 318, y: 88, w: 246, h: 62 },
    },
    edges: [
      { kind: 'dep', from: 'a', to: 'b', conflict: false, label: '', d: 'M262.0,119.0 C288.9,119.0 291.1,119.0 318.0,119.0', lx: 290, ly: 119 },
    ],
  },
  next: {
    ready_zero_conflict: [],
    ready_with_peer_conflict: ['b', 'c'],
    needs_rebase: [],
    blocked_by_deps: [],
    unlocked_plans: [],
    conflict_pairs: [{ a: 'b', b: 'c', files: ['shared.rs'], recommended_first: 'b', reason: 'already in review' }],
    actions: [{ kind: 'waiting', target: 'b', action: 'serialize_conflict', command_hint: 'coordinate', reason: 'conflict with c' }],
  },
};

const dom = new JSDOM(
  `<!doctype html><html><head><script id="graft-graph-data" type="application/json">${JSON.stringify(sampleGraph)}</script></head><body><div id="app"></div></body></html>`,
  { url: 'http://localhost/' },
);
for (const k of Object.getOwnPropertyNames(dom.window)) {
  if (k in globalThis) continue;
  try {
    globalThis[k] = dom.window[k];
  } catch {}
}
globalThis.window = dom.window;
globalThis.document = dom.window.document;

const errors = [];
dom.window.addEventListener('error', (e) => errors.push(String(e.error || e.message)));
const { mount, flushSync, App } = await import(pathToFileURL(path.join(out, 'smoke.mjs')).href);

mount(App, { target: dom.window.document.getElementById('app') });
flushSync();

const bodyText = dom.window.document.body.textContent || '';
for (const bad of ['NaN', 'undefined', '[object Object]', 'Infinity']) {
  if (bodyText.includes(bad)) {
    throw new Error(`unexpected token ${bad} in rendered output`);
  }
}
for (const need of ['Smoke Graph', 'Alpha', 'Beta', 'Gamma', 'serialize_conflict']) {
  if (!bodyText.includes(need)) {
    throw new Error(`missing expected text ${need} in rendered output`);
  }
}

for (const btn of dom.window.document.querySelectorAll('button')) {
  btn.click();
  flushSync();
}
if (errors.length) {
  throw new Error(`runtime errors: ${errors.join('; ')}`);
}
fs.rmSync(out, { recursive: true, force: true });
console.log('web smoke OK: dist verified, interactive controls passed, zero errors');
