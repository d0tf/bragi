#!/usr/bin/env node
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const SEMVER_RE = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

function printHelp() {
  console.log(`Usage: node scripts/bump-version.mjs [--dry-run] <version>

Synchronize the Bragi release version across:
  - package.json
  - src-tauri/tauri.conf.json
  - src-tauri/Cargo.toml ([package].version)
  - landing-page/index.html (softwareVersion & download-meta)

Options:
  --dry-run, -n   Preview changes without writing files
  --help, -h      Show this help message

Examples:
  node scripts/bump-version.mjs 0.2.0
  node scripts/bump-version.mjs --dry-run v0.2.0`);
}

function parseArgs(argv) {
  let dryRun = false;
  let help = false;
  let rawVersion = null;

  for (const arg of argv) {
    if (arg === '--help' || arg === '-h') {
      help = true;
    } else if (arg === '--dry-run' || arg === '-n') {
      dryRun = true;
    } else if (arg.startsWith('-')) {
      throw new Error(`Unknown option: ${arg}`);
    } else if (rawVersion === null) {
      rawVersion = arg;
    } else {
      throw new Error(`Unexpected extra argument: ${arg}`);
    }
  }

  return { dryRun, help, rawVersion };
}

function normalizeVersion(raw) {
  const clean = raw.trim().replace(/^v/i, '');
  if (!SEMVER_RE.test(clean)) {
    throw new Error(`Invalid SemVer version "${raw}". Expected X.Y.Z (e.g. 0.2.0).`);
  }
  return clean;
}

function replaceExactOnce(content, pattern, replacer, description) {
  const matches = [...content.matchAll(pattern)];
  if (matches.length !== 1) {
    throw new Error(`Expected exactly 1 match for ${description}, found ${matches.length}.`);
  }
  return content.replace(pattern, replacer);
}

function main() {
  let parsed;
  try {
    parsed = parseArgs(process.argv.slice(2));
  } catch (err) {
    console.error(`bump-version: ${err.message}`);
    printHelp();
    process.exit(1);
  }

  if (parsed.help) {
    printHelp();
    process.exit(0);
  }

  if (!parsed.rawVersion) {
    console.error('bump-version: missing <version> argument.');
    printHelp();
    process.exit(1);
  }

  let nextVersion;
  try {
    nextVersion = normalizeVersion(parsed.rawVersion);
  } catch (err) {
    console.error(`bump-version: ${err.message}`);
    process.exit(1);
  }

  const updates = [
    {
      relPath: 'package.json',
      transform: (src) =>
        replaceExactOnce(
          src,
          /("version"\s*:\s*")([^"]+)(")/g,
          (_, p1, oldVer, p3) => ({ oldVer, text: `${p1}${nextVersion}${p3}` }),
          'package.json version',
        ),
    },
    {
      relPath: 'src-tauri/tauri.conf.json',
      transform: (src) =>
        replaceExactOnce(
          src,
          /("version"\s*:\s*")([^"]+)(")/g,
          (_, p1, oldVer, p3) => ({ oldVer, text: `${p1}${nextVersion}${p3}` }),
          'src-tauri/tauri.conf.json version',
        ),
    },
    {
      relPath: 'src-tauri/Cargo.toml',
      transform: (src) =>
        replaceExactOnce(
          src,
          /(\[package\][\s\S]*?\r?\nversion\s*=\s*")([^"]+)(")/g,
          (_, p1, oldVer, p3) => ({ oldVer, text: `${p1}${nextVersion}${p3}` }),
          'src-tauri/Cargo.toml [package].version',
        ),
    },
    {
      relPath: 'landing-page/index.html',
      transform: (src) => {
        let oldSoftwareVer = null;
        let step1 = replaceExactOnce(
          src,
          /("softwareVersion"\s*:\s*")([^"]+)(")/g,
          (full, p1, oldVer, p3) => {
            oldSoftwareVer = oldVer;
            return `${p1}${nextVersion}${p3}`;
          },
          'landing-page/index.html JSON-LD softwareVersion',
        );
        let oldMetaVer = null;
        const step2 = replaceExactOnce(
          step1,
          /(<p class="download-meta">[^<]*?·\s*v)(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?)(\s*·[^<]*<\/p>)/g,
          (full, p1, oldVer, p3) => {
            oldMetaVer = oldVer;
            return `${p1}${nextVersion}${p3}`;
          },
          'landing-page/index.html download-meta version',
        );
        return {
          oldVer: `${oldSoftwareVer} / ${oldMetaVer}`,
          nextText: step2,
        };
      },
    },
  ];

  const planned = [];
  for (const item of updates) {
    const absPath = join(ROOT, item.relPath);
    const original = readFileSync(absPath, 'utf8');
    if (item.relPath === 'landing-page/index.html') {
      const { oldVer, nextText } = item.transform(original);
      planned.push({ relPath: item.relPath, absPath, oldVer, nextText, changed: nextText !== original });
    } else {
      let capturedOld = null;
      const patternMap = {
        'package.json': [/("version"\s*:\s*")([^"]+)(")/g, 'package.json version'],
        'src-tauri/tauri.conf.json': [/("version"\s*:\s*")([^"]+)(")/g, 'src-tauri/tauri.conf.json version'],
        'src-tauri/Cargo.toml': [/(\[package\][\s\S]*?\r?\nversion\s*=\s*")([^"]+)(")/g, 'src-tauri/Cargo.toml [package].version'],
      };
      const [pattern, desc] = patternMap[item.relPath];
      const nextText = replaceExactOnce(
        original,
        pattern,
        (_, p1, oldVer, p3) => {
          capturedOld = oldVer;
          return `${p1}${nextVersion}${p3}`;
        },
        desc,
      );
      planned.push({ relPath: item.relPath, absPath, oldVer: capturedOld, nextText, changed: nextText !== original });
    }
  }

  for (const entry of planned) {
    const mode = parsed.dryRun ? '[dry-run] ' : '';
    const status = entry.changed ? `${entry.oldVer} -> ${nextVersion}` : `already ${nextVersion}`;
    console.log(`${mode}${entry.relPath}: ${status}`);
    if (!parsed.dryRun && entry.changed) {
      writeFileSync(entry.absPath, entry.nextText, 'utf8');
    }
  }
}

main();
