#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, rmSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const TARGET_DIR = join(ROOT, 'src-tauri', 'target');
const DIST_DIR = join(ROOT, 'dist');
const CARGO_MANIFEST = join(ROOT, 'src-tauri', 'Cargo.toml');

function dirSizeBytes(dirPath) {
  if (!existsSync(dirPath)) return 0;
  let total = 0;
  const stack = [dirPath];
  while (stack.length > 0) {
    const current = stack.pop();
    let entries;
    try {
      entries = readdirSync(current, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      const fullPath = join(current, entry.name);
      if (entry.isDirectory()) {
        stack.push(fullPath);
      } else if (entry.isFile()) {
        try {
          total += statSync(fullPath).size;
        } catch {
          // Ignore transient files disappearing mid-walk
        }
      }
    }
  }
  return total;
}

function formatBytes(bytes) {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${bytes} B`;
}

function main() {
  const beforeTarget = dirSizeBytes(TARGET_DIR);
  const beforeDist = dirSizeBytes(DIST_DIR);
  const beforeTotal = beforeTarget + beforeDist;

  if (existsSync(TARGET_DIR)) {
    try {
      execFileSync('cargo', ['clean', '--manifest-path', CARGO_MANIFEST], {
        cwd: ROOT,
        stdio: 'inherit',
      });
    } catch (err) {
      console.error(`clean-artifacts: cargo clean failed (${err.message}); falling back to direct removal.`);
      rmSync(TARGET_DIR, { recursive: true, force: true });
    }
  }

  if (existsSync(DIST_DIR)) {
    rmSync(DIST_DIR, { recursive: true, force: true });
  }

  const afterTotal = dirSizeBytes(TARGET_DIR) + dirSizeBytes(DIST_DIR);
  const reclaimed = Math.max(0, beforeTotal - afterTotal);

  if (beforeTotal === 0) {
    console.log('clean-artifacts: already clean (no src-tauri/target or dist artifacts found).');
  } else {
    console.log(
      `clean-artifacts: reclaimed ${formatBytes(reclaimed)} (src-tauri/target: ${formatBytes(beforeTarget)}, dist: ${formatBytes(beforeDist)}).`,
    );
  }
}

main();
