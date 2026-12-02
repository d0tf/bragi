#!/usr/bin/env node
// Point every absolute site URL at a new domain.
//
//   node scripts/set-domain.mjs bragi.app
//
// Reads the current base URL from the canonical tag in index.html and replaces
// it (and any leftover placeholder URL) in index.html, listen.html, robots.txt
// and sitemap.xml. Safe to re-run.
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { checkCsp } from './check-csp.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const FILES = ['index.html', 'listen.html', 'robots.txt', 'sitemap.xml'];

const domain = (process.argv[2] || '').trim().toLowerCase();
const HOSTNAME = /^(?=.{1,253}$)(?!-)([a-z0-9-]{1,63}(?<!-)\.)+[a-z]{2,63}$/;
if (!HOSTNAME.test(domain)) {
  console.error('Usage: node scripts/set-domain.mjs <domain>   e.g. bragi.app (no https://, no path)');
  process.exit(1);
}

const index = readFileSync(join(root, 'index.html'), 'utf8');
const match = index.match(/<link rel="canonical" href="([^"]+)">/);
if (!match) {
  console.error('Could not find <link rel="canonical"> in index.html');
  process.exit(1);
}
const to = `https://${domain}/`;
// The current canonical plus any placeholder base URL that may still linger in
// a page (e.g. a page added after an earlier run).
const PLACEHOLDERS = ['https://bragi.example/', 'https://yourdomain.com/', 'https://domainkamu.com/'];
const sources = [...new Set([match[1], ...PLACEHOLDERS])].filter((url) => url !== to);

let total = 0;
for (const file of FILES) {
  const path = join(root, file);
  let text = readFileSync(path, 'utf8');
  let count = 0;
  for (const from of sources) {
    count += text.split(from).length - 1;
    text = text.split(from).join(to);
  }
  if (count) writeFileSync(path, text);
  total += count;
  console.log(`${file}: ${count} URL${count === 1 ? '' : 's'} updated`);
}
console.log(total ? `\nAll site URLs now use ${to}` : `\nAlready set to ${to}`);

if (!checkCsp(root)) process.exit(1);
