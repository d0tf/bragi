#!/usr/bin/env node
// Keep the Content-Security-Policy in vercel.json in sync with the inline
// <script> blocks in the HTML pages (JSON-LD blocks are data, not scripts).
//
//   node scripts/check-csp.mjs          check, exit 1 on mismatch
//   node scripts/check-csp.mjs --fix    rewrite the hashes in vercel.json
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const PAGES = ['index.html', '404.html', 'listen.html'];

function inlineScriptHashes(root) {
  const hashes = new Set();
  for (const page of PAGES) {
    const html = readFileSync(join(root, page), 'utf8');
    for (const [, attrs, body] of html.matchAll(/<script([^>]*)>([\s\S]*?)<\/script>/g)) {
      if (/\bsrc=/.test(attrs) || /application\/ld\+json/.test(attrs)) continue;
      hashes.add(`'sha256-${createHash('sha256').update(body, 'utf8').digest('base64')}'`);
    }
  }
  return [...hashes];
}

function cspHeader(config) {
  for (const rule of config.headers || []) {
    for (const header of rule.headers || []) {
      if (header.key.toLowerCase() === 'content-security-policy') return header;
    }
  }
  return null;
}

export function checkCsp(root, fix = false) {
  const configPath = join(root, 'vercel.json');
  const config = JSON.parse(readFileSync(configPath, 'utf8'));
  const header = cspHeader(config);
  if (!header) {
    console.error('check-csp: no Content-Security-Policy header in vercel.json');
    return false;
  }
  const wanted = inlineScriptHashes(root);
  const scriptSrc = header.value.match(/(?:^|;\s*)script-src\s+([^;]*)/i)?.[1] || '';
  const current = scriptSrc.match(/'sha256-[^']+'/g) || [];
  const ok = wanted.length === current.length && wanted.every((h) => current.includes(h));
  if (ok) {
    console.log(`check-csp: OK (${wanted.length} inline script hash${wanted.length === 1 ? '' : 'es'})`);
    return true;
  }
  if (!fix) {
    console.error('check-csp: inline scripts changed. Run `node scripts/check-csp.mjs --fix`.');
    console.error(`  expected: ${wanted.join(' ')}\n  found:    ${current.join(' ')}`);
    return false;
  }
  const nextScriptSrc = wanted.length
    ? `script-src 'self' ${wanted.join(' ')}`
    : "script-src 'self'";
  header.value = header.value.replace(/(^|;\s*)script-src(?:\s+[^;]*)?/i, (_, prefix) => `${prefix}${nextScriptSrc}`);
  writeFileSync(configPath, JSON.stringify(config, null, 2) + '\n');
  console.log(`check-csp: updated vercel.json (${wanted.join(' ')})`);
  return true;
}

const entry = process.argv[1] && resolve(process.argv[1]);
const self = resolve(fileURLToPath(import.meta.url));
const isCli = Boolean(
  entry && (process.platform === 'win32' ? entry.toLowerCase() === self.toLowerCase() : entry === self)
);
if (isCli) {
  const root = join(dirname(self), '..');
  process.exit(checkCsp(root, process.argv.includes('--fix')) ? 0 : 1);
}
