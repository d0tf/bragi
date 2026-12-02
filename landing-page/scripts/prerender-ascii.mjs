#!/usr/bin/env node
// Pre-render frame 0 of the hero ASCII aurora into every page that shows it,
// so the art paints before JavaScript runs. field() is read straight from
// js/main.js, so the two never drift apart.
//
//   node scripts/prerender-ascii.mjs
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { runInNewContext } from 'node:vm';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const PAGES = ['index.html', '404.html', 'listen.html'];
const LAYERS = ['ascii-base', 'ascii-dense', 'ascii-accent'];

const js = readFileSync(join(root, 'js/main.js'), 'utf8');
const start = js.indexOf('var RAMP');
const end = js.indexOf('var hero =');
if (start < 0 || end < 0) throw new Error('Could not find field() in js/main.js');
const frame = runInNewContext(
  js.slice(start, end) + '\nfield(0);',
  Object.create(null),
  { timeout: 1000, filename: 'main.js#field' },
);
if (
  !Array.isArray(frame) ||
  frame.length !== LAYERS.length ||
  !frame.every((layer) => typeof layer === 'string')
) {
  throw new Error('field(0) returned an unexpected frame shape');
}

for (const page of PAGES) {
  const path = join(root, page);
  let html = readFileSync(path, 'utf8');
  LAYERS.forEach((cls, i) => {
    const re = new RegExp(`(<pre class="ascii ${cls}">)[\\s\\S]*?(</pre>)`);
    if (!re.test(html)) throw new Error(`${page}: missing <pre class="ascii ${cls}">`);
    html = html.replace(re, (_, open, close) => open + frame[i] + close);
  });
  writeFileSync(path, html);
  console.log(`${page}: frame 0 written`);
}
