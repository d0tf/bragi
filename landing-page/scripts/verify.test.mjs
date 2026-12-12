import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { checkCsp } from './check-csp.mjs';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const LISTEN_JS = readFileSync(join(ROOT, 'js', 'listen.js'), 'utf8');

function stripHtmlNonTags(html) {
  return html
    .replace(/<!--[\s\S]*?-->/g, '')
    .replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, '')
    .replace(/<style\b[^>]*>[\s\S]*?<\/style>/gi, '');
}

function isLocalAssetUrl(url) {
  return Boolean(url) && !/^(?:https?:|\/\/|mailto:|tel:|data:|javascript:|#)/i.test(url);
}

function resolveInsideRoot(url, baseDir = ROOT) {
  const clean = url.replace(/[?#].*$/, '');
  const resolved = clean.startsWith('/')
    ? resolve(ROOT, clean.replace(/^\/+/, ''))
    : resolve(baseDir, clean);
  const rootPrefix = ROOT.endsWith(sep) ? ROOT : ROOT + sep;
  assert.ok(
    resolved === ROOT || resolved.startsWith(rootPrefix),
    `Path escapes landing-page root: ${url} -> ${resolved}`
  );
  return resolved;
}

function makeClassList(initial = []) {
  const set = new Set(initial);
  return {
    add(...names) {
      for (const name of names) set.add(name);
    },
    remove(...names) {
      for (const name of names) set.delete(name);
    },
    contains(name) {
      return set.has(name);
    },
    toggle(name, force) {
      if (force === undefined) {
        if (set.has(name)) {
          set.delete(name);
          return false;
        }
        set.add(name);
        return true;
      }
      if (force) {
        set.add(name);
        return true;
      }
      set.delete(name);
      return false;
    },
  };
}

function makeEmitter() {
  const listeners = new Map();
  return {
    addEventListener(type, fn, options) {
      if (typeof fn !== 'function') return;
      const list = listeners.get(type) || [];
      const once = Boolean(options && typeof options === 'object' && options.once);
      list.push({ fn, once });
      listeners.set(type, list);
    },
    removeEventListener(type, fn) {
      const list = listeners.get(type);
      if (!list) return;
      listeners.set(
        type,
        list.filter((entry) => entry.fn !== fn)
      );
    },
    dispatch(type, event = {}) {
      const list = listeners.get(type);
      if (!list || list.length === 0) return;
      const snapshot = [...list];
      const remaining = [];
      for (const entry of snapshot) {
        if (!entry.once) remaining.push(entry);
      }
      listeners.set(type, remaining);
      for (const entry of snapshot) {
        entry.fn(event);
      }
    },
    listenerCount(type) {
      if (type === undefined) {
        let total = 0;
        for (const list of listeners.values()) total += list.length;
        return total;
      }
      return (listeners.get(type) || []).length;
    },
  };
}

function makeEl(initial = {}) {
  const attrs = { ...(initial.attrs || {}) };
  const emitter = makeEmitter();
  const el = {
    hidden: Boolean(initial.hidden),
    textContent: initial.textContent ?? '',
    href: initial.href ?? '',
    src: initial.src ?? '',
    value: initial.value ?? '',
    naturalWidth: initial.naturalWidth ?? 0,
    parentNode: initial.parentNode ?? null,
    classList: makeClassList(initial.classList || []),
    _removed: false,
    _focused: false,
    _selected: false,
    setAttribute(name, value) {
      attrs[name] = String(value);
    },
    getAttribute(name) {
      return Object.prototype.hasOwnProperty.call(attrs, name) ? attrs[name] : null;
    },
    removeAttribute(name) {
      delete attrs[name];
    },
    hasAttribute(name) {
      return Object.prototype.hasOwnProperty.call(attrs, name);
    },
    remove() {
      el._removed = true;
    },
    focus() {
      el._focused = true;
    },
    select() {
      el._selected = true;
    },
    addEventListener(type, fn, options) {
      emitter.addEventListener(type, fn, options);
    },
    removeEventListener(type, fn) {
      emitter.removeEventListener(type, fn);
    },
    _dispatch(type, event) {
      emitter.dispatch(type, event);
    },
  };
  return el;
}

class MockAbortController {
  constructor() {
    const emitter = makeEmitter();
    this._emitter = emitter;
    this.signal = {
      aborted: false,
      addEventListener(type, fn, options) {
        emitter.addEventListener(type, fn, options);
      },
      removeEventListener(type, fn) {
        emitter.removeEventListener(type, fn);
      },
    };
  }

  abort() {
    if (this.signal.aborted) return;
    this.signal.aborted = true;
    this._emitter.dispatch('abort', { type: 'abort' });
  }
}

export function runListenPage(search = '', opts = {}) {
  const normalizedSearch = search
    ? (search.startsWith('?') ? search : `?${search}`)
    : '';

  const artEl = makeEl({ classList: ['ls-art'] });
  const elements = {
    'ls-art': artEl,
    'ls-card': makeEl({
      hidden: Boolean(opts.cardInitiallyHidden),
      attrs: { 'aria-busy': 'true' },
      classList: ['ls-card', 'is-loading', 'hero-fade'],
    }),
    'ls-img': makeEl({
      hidden: true,
      src: '',
      naturalWidth: 0,
      parentNode: artEl,
    }),
    'ls-invalid': makeEl({ hidden: true }),
    'ls-type': makeEl({ textContent: 'Track' }),
    'ls-title': makeEl({ textContent: 'Loading track' }),
    'ls-artist': makeEl({ textContent: 'Loading artist', hidden: false }),
    'ls-bragi': makeEl({ href: 'https://github.com/d0tf/bragi/releases/latest' }),
    'ls-ytm': makeEl({ href: 'https://music.youtube.com/' }),
    'ls-share': makeEl({ classList: ['btn', 'btn-ghost', 'btn-lg', 'ls-share'] }),
    'ls-share-label': makeEl({ textContent: 'Share' }),
    'ls-url-wrap': makeEl({ hidden: true }),
    'ls-url': makeEl({ value: '' }),
    'ls-status': makeEl({ textContent: '' }),
    'ls-source-info': makeEl({
      textContent: 'Track info from YouTube · Bragi isn’t affiliated with YouTube or Google',
    }),
  };

  let now = 0;
  let nextTimerId = 1;
  const timers = new Map();

  function setTimeoutMock(fn, delay = 0) {
    const id = nextTimerId++;
    timers.set(id, { id, fn, runAt: now + Math.max(0, Number(delay) || 0) });
    return id;
  }

  function clearTimeoutMock(id) {
    timers.delete(id);
  }

  function advanceTimers(ms) {
    const target = now + Math.max(0, Number(ms) || 0);
    while (true) {
      let earliest = null;
      for (const timer of timers.values()) {
        if (timer.runAt <= target && (!earliest || timer.runAt < earliest.runAt || (timer.runAt === earliest.runAt && timer.id < earliest.id))) {
          earliest = timer;
        }
      }
      if (!earliest) break;
      timers.delete(earliest.id);
      now = earliest.runAt;
      earliest.fn();
    }
    now = target;
  }

  const navigations = [];
  const replaceStateCalls = [];
  const fetchCalls = [];
  const copiedTexts = [];
  const shareCalls = [];

  let locOrigin = opts.origin ?? 'https://bragi.teamtom.club';
  let locPathname = opts.pathname ?? '/listen';
  let locSearch = normalizedSearch;
  let locHash = opts.hash ?? '';

  const location = {
    get origin() {
      return locOrigin;
    },
    set origin(value) {
      locOrigin = String(value);
    },
    get protocol() {
      if (opts.protocol) return String(opts.protocol);
      if (locOrigin === 'null' || locOrigin.startsWith('file:')) return 'file:';
      try {
        return new URL(locOrigin).protocol;
      } catch {
        return '';
      }
    },
    get pathname() {
      return locPathname;
    },
    set pathname(value) {
      locPathname = String(value);
    },
    get search() {
      return locSearch;
    },
    set search(value) {
      locSearch = String(value);
    },
    get hash() {
      return locHash;
    },
    set hash(value) {
      locHash = String(value);
    },
    get href() {
      const base = locOrigin === 'null' ? '' : locOrigin;
      return `${base}${locPathname}${locSearch}${locHash}`;
    },
    set href(value) {
      navigations.push(String(value));
    },
  };

  const history = {
    replaceState(_state, _title, url) {
      const urlStr = String(url);
      replaceStateCalls.push(urlStr);
      const parsed = new URL(urlStr, 'https://example.com');
      locPathname = parsed.pathname;
      locSearch = parsed.search;
      locHash = parsed.hash;
    },
  };

  let docHidden = Boolean(opts.hidden);
  let docHasFocus = opts.hasFocus ?? true;
  const docEmitter = makeEmitter();
  const winEmitter = makeEmitter();

  const document = {
    title: 'Listen on Bragi',
    get hidden() {
      return docHidden;
    },
    hasFocus() {
      return docHasFocus;
    },
    getElementById(id) {
      const el = elements[id];
      return el && !el._removed ? el : null;
    },
    addEventListener(type, fn, options) {
      docEmitter.addEventListener(type, fn, options);
    },
    removeEventListener(type, fn) {
      docEmitter.removeEventListener(type, fn);
    },
  };

  let fetchImpl;
  if (opts.fetch === null) {
    fetchImpl = undefined;
  } else if (opts.fetch === 'hang') {
    fetchImpl = (url, init) => {
      fetchCalls.push({ url, init });
      return new Promise(() => {});
    };
  } else if (typeof opts.fetch === 'function') {
    fetchImpl = (url, init) => {
      fetchCalls.push({ url, init });
      return opts.fetch(url, init);
    };
  } else {
    fetchImpl = async (url, init) => {
      fetchCalls.push({ url, init });
      const oembed = opts.oembed || {};
      return {
        ok: oembed.ok ?? true,
        status: oembed.status ?? 200,
        json: async () =>
          Object.hasOwn(oembed, 'data')
            ? oembed.data
            : {
                title: 'Test Track',
                author_name: 'Test Artist - Topic',
                provider_name: 'YouTube',
              },
      };
    };
  }

  const navigator = {};
  if (opts.clipboard !== false) {
    navigator.clipboard = {
      writeText(text) {
        copiedTexts.push(text);
        if (opts.clipboard === 'reject') {
          return Promise.reject(new Error('Clipboard denied'));
        }
        return Promise.resolve();
      },
    };
  }
  if (typeof opts.share === 'function') {
    navigator.share = (payload) => {
      shareCalls.push(payload);
      return opts.share(payload);
    };
  }

  const sandbox = {
    URL,
    URLSearchParams,
    AbortController: MockAbortController,
    document,
    location,
    history,
    navigator,
    fetch: fetchImpl,
    setTimeout: setTimeoutMock,
    clearTimeout: clearTimeoutMock,
    matchMedia: () => ({ matches: Boolean(opts.coarsePointer) }),
    addEventListener(type, fn, options) {
      winEmitter.addEventListener(type, fn, options);
    },
    removeEventListener(type, fn) {
      winEmitter.removeEventListener(type, fn);
    },
    console,
  };
  sandbox.window = sandbox;

  vm.createContext(sandbox);
  vm.runInContext(LISTEN_JS, sandbox, { filename: 'listen.js', timeout: 1000 });

  function click(id, eventInit = {}) {
    const el = elements[id];
    assert.ok(el, `Unknown element #${id}`);
    const event = {
      type: 'click',
      button: eventInit.button ?? 0,
      metaKey: Boolean(eventInit.metaKey),
      ctrlKey: Boolean(eventInit.ctrlKey),
      shiftKey: Boolean(eventInit.shiftKey),
      defaultPrevented: false,
      preventDefault() {
        event.defaultPrevented = true;
      },
    };
    el._dispatch('click', event);
    return event;
  }

  return {
    elements,
    $: (id) => document.getElementById(id),
    isRemoved: (id) => Boolean(elements[id]?._removed),
    document,
    window: sandbox,
    location,
    fetchCalls,
    replaceStateCalls,
    navigations,
    copiedTexts,
    shareCalls,
    click,
    triggerImgLoad(naturalWidth = 480) {
      elements['ls-img'].naturalWidth = naturalWidth;
      elements['ls-img']._dispatch('load', { type: 'load' });
    },
    triggerImgError() {
      elements['ls-img']._dispatch('error', { type: 'error' });
    },
    dispatchWindowEvent(type, event = {}) {
      winEmitter.dispatch(type, { type, ...event });
    },
    dispatchDocumentEvent(type, event = {}) {
      docEmitter.dispatch(type, { type, ...event });
    },
    windowListenerCount: (type) => winEmitter.listenerCount(type),
    documentListenerCount: (type) => docEmitter.listenerCount(type),
    setHidden(value) {
      docHidden = Boolean(value);
    },
    setHasFocus(value) {
      docHasFocus = Boolean(value);
    },
    advanceTimers,
    pendingTimerCount: () => timers.size,
    async flush() {
      await new Promise((resolveImmediate) => setImmediate(resolveImmediate));
      await new Promise((resolveImmediate) => setImmediate(resolveImmediate));
    },
  };
}

function createCspFixture(cspValue, scriptsByPage) {
  const dir = mkdtempSync(join(tmpdir(), 'bragi-csp-'));
  const pages = {
    'index.html': '<!doctype html><html><head></head><body></body></html>',
    '404.html': '<!doctype html><html><head></head><body></body></html>',
    'listen.html': '<!doctype html><html><head></head><body></body></html>',
    ...scriptsByPage,
  };
  for (const [name, content] of Object.entries(pages)) {
    writeFileSync(join(dir, name), content, 'utf8');
  }
  const config = {
    headers: [
      {
        source: '/(.*)',
        headers: [{ key: 'Content-Security-Policy', value: cspValue }],
      },
    ],
  };
  writeFileSync(join(dir, 'vercel.json'), JSON.stringify(config, null, 2) + '\n', 'utf8');
  return dir;
}

// ---------------------------------------------------------------------------
// 1. CSP & Vercel security configuration tests
// ---------------------------------------------------------------------------

test('checkCsp passes on live landing-page directory', () => {
  assert.equal(checkCsp(ROOT, false), true);
});

test('checkCsp ignores sha256 hashes in style-src when script-src is valid', () => {
  const dir = createCspFixture(
    "default-src 'self'; script-src 'self' 'sha256-OLD='; style-src 'self' 'sha256-STYLEHASH='",
    {
      'index.html': '<!doctype html><script>console.log(1);</script>',
    }
  );
  try {
    assert.equal(checkCsp(dir, true), true);
    const updated = JSON.parse(readFileSync(join(dir, 'vercel.json'), 'utf8'));
    const csp = updated.headers[0].headers[0].value;
    assert.match(csp, /style-src 'self' 'sha256-STYLEHASH='/);
    assert.equal(checkCsp(dir, false), true);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('checkCsp fails when script-src lacks the script hash even if style-src has it', () => {
  const dir = createCspFixture(
    "default-src 'self'; script-src 'self'; style-src 'self'",
    {
      'index.html': '<!doctype html><script>console.log("x");</script>',
    }
  );
  try {
    assert.equal(checkCsp(dir, true), true);
    const updated = JSON.parse(readFileSync(join(dir, 'vercel.json'), 'utf8'));
    const csp = updated.headers[0].headers[0].value;
    const hash = csp.match(/script-src 'self' ('sha256-[^']+')/)?.[1];
    assert.ok(hash, 'expected computed sha256 hash in script-src');

    updated.headers[0].headers[0].value = `default-src 'self'; script-src 'self'; style-src 'self' ${hash}`;
    writeFileSync(join(dir, 'vercel.json'), JSON.stringify(updated, null, 2) + '\n', 'utf8');

    assert.equal(checkCsp(dir, false), false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('checkCsp --fix updates vercel.json for 1 inline script and passes re-check', () => {
  const dir = createCspFixture(
    "default-src 'self'; script-src 'self' 'sha256-STALE='; style-src 'self'",
    {
      'index.html': '<!doctype html><script>document.documentElement.className="js";</script>',
    }
  );
  try {
    assert.equal(checkCsp(dir, false), false);
    assert.equal(checkCsp(dir, true), true);
    assert.equal(checkCsp(dir, false), true);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('checkCsp --fix with 0 inline scripts writes "script-src \'self\';" with no trailing space', () => {
  const dir = createCspFixture(
    "default-src 'self'; script-src 'self' 'sha256-STALE='; style-src 'self'",
    {}
  );
  try {
    assert.equal(checkCsp(dir, true), true);
    const updated = JSON.parse(readFileSync(join(dir, 'vercel.json'), 'utf8'));
    const csp = updated.headers[0].headers[0].value;
    assert.ok(csp.includes("script-src 'self';"), `Unexpected CSP formatting: ${csp}`);
    assert.equal(csp.includes("script-src 'self' ;"), false);
    assert.equal(checkCsp(dir, false), true);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('vercel.json and .vercelignore enforce security headers and zero-dependency layout', () => {
  const config = JSON.parse(readFileSync(join(ROOT, 'vercel.json'), 'utf8'));
  assert.equal(config.cleanUrls, true);
  assert.equal(config.trailingSlash, false);

  const globalRule = (config.headers || []).find((rule) => rule.source === '/(.*)');
  assert.ok(globalRule, 'Missing /(.*) header rule');
  const globalHeaders = new Map(
    globalRule.headers.map((h) => [h.key.toLowerCase(), h.value])
  );

  assert.match(globalHeaders.get('strict-transport-security') || '', /max-age=\d+/);
  assert.equal(globalHeaders.get('x-content-type-options'), 'nosniff');
  assert.equal(globalHeaders.get('x-frame-options'), 'DENY');

  const csp = globalHeaders.get('content-security-policy') || '';
  for (const directive of [
    "default-src 'self'",
    "script-src 'self'",
    "frame-ancestors 'none'",
    "object-src 'none'",
    "base-uri 'self'",
    "form-action 'none'",
    'upgrade-insecure-requests',
  ]) {
    assert.ok(csp.includes(directive), `CSP missing directive: ${directive}`);
  }

  const listenRule = (config.headers || []).find((rule) => rule.source === '/listen');
  assert.ok(listenRule, 'Missing /listen header rule');
  const listenHeaders = new Map(
    listenRule.headers.map((h) => [h.key.toLowerCase(), h.value])
  );
  assert.equal(listenHeaders.get('x-robots-tag'), 'noindex, nofollow, noarchive');

  const vercelignore = readFileSync(join(ROOT, '.vercelignore'), 'utf8')
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  assert.ok(vercelignore.includes('scripts'), '.vercelignore must exclude scripts');
  assert.ok(vercelignore.includes('README.md'), '.vercelignore must exclude README.md');

  assert.equal(existsSync(join(ROOT, 'package.json')), false, 'landing-page/package.json must not exist');
  assert.equal(existsSync(join(ROOT, 'node_modules')), false, 'landing-page/node_modules must not exist');
});

// ---------------------------------------------------------------------------
// 2. Static asset integrity, #anchor integrity, and forbidden DOM sink scan
// ---------------------------------------------------------------------------

test('HTML pages, site.webmanifest, and main.css reference only existing local assets', () => {
  const checkedPaths = [];
  for (const page of ['index.html', 'listen.html', '404.html']) {
    const stripped = stripHtmlNonTags(readFileSync(join(ROOT, page), 'utf8'));

    for (const [, href] of stripped.matchAll(/<link\b[^>]*\bhref\s*=\s*["']([^"']+)["']/gi)) {
      if (!isLocalAssetUrl(href)) continue;
      const target = resolveInsideRoot(href);
      assert.equal(existsSync(target), true, `${page}: missing <link href="${href}">`);
      checkedPaths.push(target);
    }

    for (const [, src] of stripped.matchAll(/(?<![-\w])src\s*=\s*["']([^"']+)["']/gi)) {
      if (!isLocalAssetUrl(src)) continue;
      const target = resolveInsideRoot(src);
      assert.equal(existsSync(target), true, `${page}: missing src="${src}"`);
      checkedPaths.push(target);
    }

    for (const [, srcset] of stripped.matchAll(/(?<![-\w])srcset\s*=\s*["']([^"']+)["']/gi)) {
      for (const candidate of srcset.split(',')) {
        const url = candidate.trim().split(/\s+/)[0];
        if (!isLocalAssetUrl(url)) continue;
        const target = resolveInsideRoot(url);
        assert.equal(existsSync(target), true, `${page}: missing srcset asset "${url}"`);
        checkedPaths.push(target);
      }
    }
  }

  const manifest = JSON.parse(readFileSync(join(ROOT, 'site.webmanifest'), 'utf8'));
  assert.ok(Array.isArray(manifest.icons) && manifest.icons.length > 0, 'site.webmanifest has icons');
  for (const icon of manifest.icons) {
    assert.ok(isLocalAssetUrl(icon.src), `Expected local icon path in manifest: ${icon.src}`);
    const target = resolveInsideRoot(icon.src);
    assert.equal(existsSync(target), true, `site.webmanifest: missing icon "${icon.src}"`);
    checkedPaths.push(target);
  }

  const cssPath = join(ROOT, 'css', 'main.css');
  const css = readFileSync(cssPath, 'utf8');
  for (const [, block] of css.matchAll(/@font-face\s*\{([^}]*)\}/gi)) {
    for (const [, url] of block.matchAll(/url\(\s*["']?([^"')]+)["']?\s*\)/gi)) {
      if (!isLocalAssetUrl(url)) continue;
      const target = resolveInsideRoot(url, dirname(cssPath));
      assert.equal(existsSync(target), true, `css/main.css: missing @font-face font "${url}"`);
      checkedPaths.push(target);
    }
  }

  assert.ok(checkedPaths.length >= 25, `Expected >= 25 checked local assets, got ${checkedPaths.length}`);
});

test('HTML same-page and cross-page #anchor links resolve to existing IDs in index.html', () => {
  const indexStripped = stripHtmlNonTags(readFileSync(join(ROOT, 'index.html'), 'utf8'));
  const indexIds = new Set();
  for (const [, id] of indexStripped.matchAll(/\bid\s*=\s*["']([^"']+)["']/gi)) {
    indexIds.add(id);
  }
  assert.ok(indexIds.size > 0, 'Expected IDs in index.html');

  const samePageAnchors = [];
  for (const [, fragment] of indexStripped.matchAll(/\bhref\s*=\s*["']#([^"']+)["']/gi)) {
    samePageAnchors.push(fragment);
    assert.equal(indexIds.has(fragment), true, `index.html: missing target id="${fragment}"`);
  }
  assert.ok(samePageAnchors.length > 0, 'Expected same-page #anchor links in index.html');

  for (const page of ['listen.html', '404.html']) {
    const stripped = stripHtmlNonTags(readFileSync(join(ROOT, page), 'utf8'));
    for (const [, fragment] of stripped.matchAll(/\bhref\s*=\s*["']\/#([^"']+)["']/gi)) {
      assert.equal(indexIds.has(fragment), true, `${page}: /#${fragment} missing in index.html`);
    }
  }
});

test('HTML pages and JS files contain zero forbidden DOM sinks or dynamic eval', () => {
  const files = [
    ...readdirSync(ROOT)
      .filter((name) => name.endsWith('.html'))
      .map((name) => join(ROOT, name)),
    ...readdirSync(join(ROOT, 'js'))
      .filter((name) => name.endsWith('.js'))
      .map((name) => join(ROOT, 'js', name)),
  ];
  assert.ok(files.length >= 5, 'Expected HTML and JS files to scan');

  const forbidden = /\b(?:innerHTML|outerHTML|insertAdjacentHTML)\b|\bdocument\.write\s*\(|\beval\s*\(|\bnew\s+Function\s*\(/;
  for (const file of files) {
    const content = readFileSync(file, 'utf8');
    const match = content.match(forbidden);
    assert.equal(match, null, `Forbidden DOM sink/eval "${match?.[0]}" found in ${file}`);
  }
});

// ---------------------------------------------------------------------------
// 3. listen.js baseline characterization tests
// ---------------------------------------------------------------------------

test('listen.js strips tracking params and loads oEmbed metadata + artwork for valid track', async () => {
  const harness = runListenPage('?v=HBuKgYt4aeM&si=tracker', {
    oembed: {
      ok: true,
      status: 200,
      data: {
        title: 'Nights',
        author_name: 'Frank Ocean - Topic',
        provider_name: 'YouTube',
      },
    },
  });

  assert.deepEqual(harness.replaceStateCalls, ['/listen?v=HBuKgYt4aeM']);
  assert.equal(harness.$('ls-type').textContent, 'Track');
  assert.equal(harness.$('ls-ytm').href, 'https://music.youtube.com/watch?v=HBuKgYt4aeM');
  assert.equal(harness.$('ls-card').hidden, false);
  assert.equal(harness.$('ls-invalid').hidden, true);
  assert.equal(harness.fetchCalls.length, 1);

  await harness.flush();
  assert.equal(harness.$('ls-title').textContent, 'Nights');
  assert.equal(harness.$('ls-artist').textContent, 'Frank Ocean');
  assert.equal(harness.$('ls-artist').hidden, false);
  assert.equal(harness.$('ls-card').classList.contains('is-loading'), false);
  assert.equal(harness.$('ls-card').hasAttribute('aria-busy'), false);

  harness.triggerImgLoad(480);
  assert.equal(harness.$('ls-img').hidden, false);
  assert.equal(harness.elements['ls-art'].classList.contains('has-img'), true);
});

test('listen.js maps collection IDs (list, browse, channel) with zero fetch calls', () => {
  const cases = [
    {
      search: '?list=PLabc123&si=tracker',
      expectedClean: '/listen?list=PLabc123',
      expectedLabel: 'Playlist',
      expectedUrl: 'https://music.youtube.com/playlist?list=PLabc123',
    },
    {
      search: '?browse=MPREb_123',
      expectedClean: null,
      expectedLabel: 'Album',
      expectedUrl: 'https://music.youtube.com/browse/MPREb_123',
    },
    {
      search: '?channel=UC123456',
      expectedClean: null,
      expectedLabel: 'Artist',
      expectedUrl: 'https://music.youtube.com/channel/UC123456',
    },
  ];

  for (const tc of cases) {
    const harness = runListenPage(tc.search);
    assert.equal(harness.$('ls-type').textContent, tc.expectedLabel);
    assert.equal(harness.$('ls-ytm').href, tc.expectedUrl);
    assert.equal(harness.$('ls-card').hidden, false);
    assert.equal(harness.$('ls-invalid').hidden, true);
    assert.equal(harness.fetchCalls.length, 0);
    if (tc.expectedClean) {
      assert.deepEqual(harness.replaceStateCalls, [tc.expectedClean]);
    }
  }
});

test('listen.js shows invalid state and makes zero fetch calls for malformed or missing IDs', () => {
  for (const search of ['?v=../evil', '?v=', '']) {
    const harness = runListenPage(search);
    assert.equal(harness.$('ls-invalid').hidden, false, `Expected #ls-invalid visible for ${JSON.stringify(search)}`);
    assert.equal(harness.$('ls-card').hidden, true, `Expected #ls-card hidden for ${JSON.stringify(search)}`);
    assert.equal(harness.document.title, 'Link not valid · Bragi');
    assert.equal(harness.fetchCalls.length, 0);
  }
});

test('listen.js falls back to generic title and removes artwork on phishing URL in oEmbed title', async () => {
  const harness = runListenPage('?v=HBuKgYt4aeM', {
    oembed: {
      ok: true,
      status: 200,
      data: {
        title: 'Free gift at https://evil.example',
        author_name: 'Phish',
        provider_name: 'YouTube',
      },
    },
  });

  await harness.flush();
  assert.equal(harness.$('ls-title').textContent, 'YouTube Music Track');
  assert.equal(harness.$('ls-artist').hidden, true);
  assert.equal(harness.$('ls-img'), null);
  assert.equal(harness.isRemoved('ls-img'), true);
  assert.equal(harness.elements['ls-art'].classList.contains('has-img'), false);
});

// ---------------------------------------------------------------------------
// 4. Plan 069 security & validation tests (fail-closed gate, confusables, IDs)
// ---------------------------------------------------------------------------

test('listen.js fails closed on !window.fetch even if artwork loads', () => {
  const harness = runListenPage('?v=HBuKgYt4aeM', { fetch: null });
  harness.triggerImgLoad(480);

  assert.equal(harness.fetchCalls.length, 0);
  assert.equal(harness.$('ls-title').textContent, 'YouTube Music Track');
  assert.equal(harness.$('ls-artist').hidden, true);
  assert.equal(harness.$('ls-img'), null);
  assert.equal(harness.isRemoved('ls-img'), true);
  assert.equal(harness.elements['ls-art'].classList.contains('has-img'), false);
  assert.equal(harness.$('ls-card').classList.contains('is-loading'), false);
  assert.equal(harness.$('ls-card').hasAttribute('aria-busy'), false);
});

test('listen.js fails closed on oEmbed timeout even when artwork loads before timeout', () => {
  const harness = runListenPage('?v=HBuKgYt4aeM', { fetch: 'hang' });

  harness.triggerImgLoad(480);
  assert.equal(harness.elements['ls-img'].hidden, true);
  assert.equal(harness.elements['ls-art'].classList.contains('has-img'), false);

  harness.advanceTimers(2500);
  assert.equal(harness.fetchCalls.length, 1);
  assert.equal(harness.fetchCalls[0].init.signal.aborted, true);
  assert.equal(harness.$('ls-title').textContent, 'YouTube Music Track');
  assert.equal(harness.$('ls-artist').hidden, true);
  assert.equal(harness.$('ls-img'), null);
  assert.equal(harness.isRemoved('ls-img'), true);
  assert.equal(harness.elements['ls-art'].classList.contains('has-img'), false);
  assert.equal(harness.pendingTimerCount(), 0);
});

test('listen.js fails closed on HTTP 401 and network rejection', async () => {
  const cases = [
    { oembed: { ok: false, status: 401 } },
    { fetch: () => Promise.reject(new Error('offline')) },
  ];

  for (const opts of cases) {
    const harness = runListenPage('?v=HBuKgYt4aeM', opts);
    harness.triggerImgLoad(480);
    await harness.flush();

    assert.equal(harness.$('ls-title').textContent, 'YouTube Music Track');
    assert.equal(harness.$('ls-artist').hidden, true);
    assert.equal(harness.$('ls-img'), null);
    assert.equal(harness.isRemoved('ls-img'), true);
    assert.equal(harness.elements['ls-art'].classList.contains('has-img'), false);
    assert.equal(harness.pendingTimerCount(), 0);
  }
});

test('listen.js fails closed on malformed, non-YouTube, or empty-title oEmbed JSON', async () => {
  const badPayloads = [
    { oembed: { ok: true, status: 200, data: null } },
    { oembed: { ok: true, status: 200, data: 'not-an-object' } },
    { oembed: { ok: true, status: 200, data: [] } },
    { oembed: { ok: true, status: 200, data: { author_name: 'Artist', provider_name: 'YouTube' } } },
    { oembed: { ok: true, status: 200, data: { title: 42, provider_name: 'YouTube' } } },
    { oembed: { ok: true, status: 200, data: { title: ' \u200B\u034F\u3164 ', provider_name: 'YouTube' } } },
    { oembed: { ok: true, status: 200, data: { title: 'Ok Track', provider_name: 'Vimeo' } } },
    {
      fetch: async () => ({
        ok: true,
        status: 200,
        json: async () => {
          throw new SyntaxError('Unexpected token');
        },
      }),
    },
  ];

  for (const opts of badPayloads) {
    const harness = runListenPage('?v=HBuKgYt4aeM', opts);
    harness.triggerImgLoad(480);
    await harness.flush();

    assert.equal(harness.$('ls-title').textContent, 'YouTube Music Track');
    assert.equal(harness.$('ls-artist').hidden, true);
    assert.equal(harness.$('ls-img'), null);
    assert.equal(harness.isRemoved('ls-img'), true);
    assert.equal(harness.elements['ls-art'].classList.contains('has-img'), false);
    assert.equal(harness.pendingTimerCount(), 0);
  }
});

test('listen.js accepts valid oEmbed payload when provider_name is omitted', async () => {
  const harness = runListenPage('?v=HBuKgYt4aeM', {
    oembed: {
      ok: true,
      status: 200,
      data: {
        title: 'Clean Song',
        author_name: 'Clean Artist - Topic',
      },
    },
  });

  await harness.flush();
  harness.triggerImgLoad(480);

  assert.equal(harness.$('ls-title').textContent, 'Clean Song');
  assert.equal(harness.$('ls-artist').textContent, 'Clean Artist');
  assert.equal(harness.$('ls-artist').hidden, false);
  assert.equal(harness.$('ls-img').hidden, false);
  assert.equal(harness.elements['ls-art'].classList.contains('has-img'), true);
});

test('listen.js blocks NFKC, lookalike, hidden-char, punycode, and dot-obfuscated payloads in title and author', async () => {
  const unsafeStrings = [
    'ｈｔｔｐｓ：／／ｅｖｉｌ．ｃｏｍ',
    'evil\u3002com',
    'evil\u2024com',
    'evil\uFE52com',
    'evil\uFF0Ecom',
    'https\uFF1A\uFF0F\uFF0Fevil.com',
    'https\uFE55\u2215\u2044evil.com',
    '\uFF20scammer',
    'evil\u034F.com',
    'evil\u061C.com',
    'evil\u180E.com',
    'evil\u2060.com',
    'evil\u2065.com',
    'evil\u3164.com',
    'evil\uFE00.com',
    'evil\uFE0F.com',
    'evil\uFFA0.com',
    'Visit xn--e1afmkfd.com',
    'Visit xn--e1afmkfd',
    'join app[.]dev',
    'join app(.)cloud',
    'try site(dot)ai',
    'check page.tech',
    'go to evil dot xyz',
  ];

  for (const payload of unsafeStrings) {
    const titleHarness = runListenPage('?v=HBuKgYt4aeM', {
      oembed: {
        ok: true,
        status: 200,
        data: { title: payload, author_name: 'Artist', provider_name: 'YouTube' },
      },
    });
    titleHarness.triggerImgLoad(480);
    await titleHarness.flush();
    assert.equal(titleHarness.$('ls-title').textContent, 'YouTube Music Track', `Expected title suppression for ${JSON.stringify(payload)}`);
    assert.equal(titleHarness.$('ls-artist').hidden, true);
    assert.equal(titleHarness.isRemoved('ls-img'), true);
    assert.equal(titleHarness.elements['ls-art'].classList.contains('has-img'), false);

    const authorHarness = runListenPage('?v=HBuKgYt4aeM', {
      oembed: {
        ok: true,
        status: 200,
        data: { title: 'Innocent Song', author_name: payload, provider_name: 'YouTube' },
      },
    });
    authorHarness.triggerImgLoad(480);
    await authorHarness.flush();
    assert.equal(authorHarness.$('ls-title').textContent, 'YouTube Music Track', `Expected author suppression for ${JSON.stringify(payload)}`);
    assert.equal(authorHarness.$('ls-artist').hidden, true);
    assert.equal(authorHarness.isRemoved('ls-img'), true);
    assert.equal(authorHarness.elements['ls-art'].classList.contains('has-img'), false);
  }
});

test('listen.js preserves legitimate English Dot titles and multilingual titles with artwork', async () => {
  const safeTitles = [
    { title: 'Polka Dot Live', author_name: 'Accordion Trio - Topic', artist: 'Accordion Trio' },
    { title: 'Connect the Dot to You', author_name: 'Indie Band', artist: 'Indie Band' },
    { title: 'Red Dot in the Sky', author_name: 'Synth Project', artist: 'Synth Project' },
    { title: '砂の惑星 - DUNE (feat. Hatsune Miku)', author_name: 'Hachi - Topic', artist: 'Hachi' },
  ];

  for (const tc of safeTitles) {
    const harness = runListenPage('?v=HBuKgYt4aeM', {
      oembed: {
        ok: true,
        status: 200,
        data: {
          title: tc.title,
          author_name: tc.author_name,
          provider_name: 'YouTube',
        },
      },
    });
    await harness.flush();
    harness.triggerImgLoad(480);

    assert.equal(harness.$('ls-title').textContent, tc.title);
    assert.equal(harness.$('ls-artist').textContent, tc.artist);
    assert.equal(harness.$('ls-artist').hidden, false);
    assert.equal(harness.$('ls-img').hidden, false);
    assert.equal(harness.elements['ls-art'].classList.contains('has-img'), true);
  }
});

test('listen.js enforces 11-char ?v= vs 2-64 char collections and unhides #ls-card on valid links', () => {
  const invalidSearches = [
    '?v=abc',
    '?v=1234567890',
    '?v=123456789012',
    '?v=FREE_NITRO_CLICK_HERE',
    '?v=abc$defghij',
    '?v=bad&list=PLabc123_XYZ',
    '?list=a',
    '?browse=a',
    '?channel=a',
    `?list=${'a'.repeat(65)}`,
    `?browse=${'a'.repeat(65)}`,
    `?channel=${'a'.repeat(65)}`,
  ];

  for (const search of invalidSearches) {
    const harness = runListenPage(search, { cardInitiallyHidden: true });
    assert.equal(harness.$('ls-invalid').hidden, false, `Expected #ls-invalid visible for ${search}`);
    assert.equal(harness.$('ls-card').hidden, true, `Expected #ls-card hidden for ${search}`);
    assert.equal(harness.fetchCalls.length, 0);
    assert.equal(harness.elements['ls-img'].src, '');
    assert.deepEqual(harness.replaceStateCalls, ['/listen']);
  }

  const validSearches = [
    '?v=HBuKgYt4aeM',
    '?list=ab',
    `?list=${'a'.repeat(64)}`,
    '?list=PLabc123_XYZ',
    '?browse=MPREb_n8cQcZ6OIsB',
    '?channel=UCC_OGcKdYY-aWFvVMFVGbzw',
  ];

  for (const search of validSearches) {
    const harness = runListenPage(search, { cardInitiallyHidden: true });
    assert.equal(harness.$('ls-card').hidden, false, `Expected #ls-card unhidden for ${search}`);
    assert.equal(harness.$('ls-invalid').hidden, true, `Expected #ls-invalid hidden for ${search}`);
  }
});

// ---------------------------------------------------------------------------
// 5. Plan 070 deep-link handoff, OLAK5uy_ album label, and Share parity tests
// ---------------------------------------------------------------------------

test('listen.js deep-link navigates to bragi:// immediately and falls back to DOWNLOAD_URL at 2500ms (not 1200ms)', async () => {
  const harness = runListenPage('?v=HBuKgYt4aeM');
  await harness.flush();
  assert.equal(harness.pendingTimerCount(), 0);

  const ev = harness.click('ls-bragi');
  assert.equal(ev.defaultPrevented, true);
  assert.deepEqual(harness.navigations, ['bragi://play?v=HBuKgYt4aeM']);
  assert.equal(harness.pendingTimerCount(), 1);
  assert.equal(harness.windowListenerCount('blur'), 1);
  assert.equal(harness.windowListenerCount('pagehide'), 1);
  assert.equal(harness.documentListenerCount('visibilitychange'), 1);

  harness.advanceTimers(1200);
  assert.deepEqual(harness.navigations, ['bragi://play?v=HBuKgYt4aeM']);
  assert.equal(harness.pendingTimerCount(), 1);

  harness.advanceTimers(1299);
  assert.deepEqual(harness.navigations, ['bragi://play?v=HBuKgYt4aeM']);
  assert.equal(harness.pendingTimerCount(), 1);

  harness.advanceTimers(1);
  assert.deepEqual(harness.navigations, [
    'bragi://play?v=HBuKgYt4aeM',
    'https://github.com/d0tf/bragi/releases/latest',
  ]);
  assert.equal(harness.pendingTimerCount(), 0);
  assert.equal(harness.windowListenerCount(), 0);
  assert.equal(harness.documentListenerCount(), 0);

  for (const eventInit of [
    { ctrlKey: true },
    { metaKey: true },
    { shiftKey: true },
    { button: 1 },
  ]) {
    const modHarness = runListenPage('?v=HBuKgYt4aeM');
    await modHarness.flush();
    const modEv = modHarness.click('ls-bragi', eventInit);
    assert.equal(modEv.defaultPrevented, false);
    assert.deepEqual(modHarness.navigations, []);
    assert.equal(modHarness.pendingTimerCount(), 0);
    assert.equal(modHarness.windowListenerCount(), 0);
    assert.equal(modHarness.documentListenerCount(), 0);
  }
});

test('listen.js cancels deep-link fallback on window blur, window pagehide, and document visibilitychange (hidden=true)', async () => {
  const triggers = [
    (h) => h.dispatchWindowEvent('blur'),
    (h) => h.dispatchWindowEvent('pagehide'),
    (h) => {
      h.setHidden(true);
      h.dispatchDocumentEvent('visibilitychange');
    },
  ];

  for (const trigger of triggers) {
    const harness = runListenPage('?v=HBuKgYt4aeM');
    await harness.flush();
    assert.equal(harness.pendingTimerCount(), 0);

    harness.click('ls-bragi');
    assert.deepEqual(harness.navigations, ['bragi://play?v=HBuKgYt4aeM']);
    assert.equal(harness.pendingTimerCount(), 1);

    harness.advanceTimers(400);
    trigger(harness);

    assert.equal(harness.pendingTimerCount(), 0);
    assert.equal(harness.windowListenerCount(), 0);
    assert.equal(harness.documentListenerCount(), 0);

    harness.advanceTimers(3000);
    assert.deepEqual(harness.navigations, ['bragi://play?v=HBuKgYt4aeM']);
  }
});

test('listen.js ignores visibilitychange when document.hidden is false and keeps listener attached', async () => {
  // Subcase A: visibilitychange with hidden=false does not cancel or detach, so fallback fires at 2500ms.
  const harnessA = runListenPage('?v=HBuKgYt4aeM');
  await harnessA.flush();
  harnessA.click('ls-bragi');
  harnessA.advanceTimers(500);
  harnessA.setHidden(false);
  harnessA.dispatchDocumentEvent('visibilitychange');

  assert.equal(harnessA.pendingTimerCount(), 1);
  assert.equal(harnessA.documentListenerCount('visibilitychange'), 1);
  assert.equal(harnessA.windowListenerCount('blur'), 1);
  assert.equal(harnessA.windowListenerCount('pagehide'), 1);

  harnessA.advanceTimers(2000);
  assert.deepEqual(harnessA.navigations, [
    'bragi://play?v=HBuKgYt4aeM',
    'https://github.com/d0tf/bragi/releases/latest',
  ]);
  assert.equal(harnessA.pendingTimerCount(), 0);
  assert.equal(harnessA.windowListenerCount(), 0);
  assert.equal(harnessA.documentListenerCount(), 0);

  // Subcase B: visibilitychange(hidden=false) followed by visibilitychange(hidden=true) cancels fallback.
  const harnessB = runListenPage('?v=HBuKgYt4aeM');
  await harnessB.flush();
  harnessB.click('ls-bragi');
  harnessB.dispatchDocumentEvent('visibilitychange');
  assert.equal(harnessB.pendingTimerCount(), 1);
  assert.equal(harnessB.documentListenerCount('visibilitychange'), 1);

  harnessB.setHidden(true);
  harnessB.dispatchDocumentEvent('visibilitychange');
  assert.equal(harnessB.pendingTimerCount(), 0);
  assert.equal(harnessB.windowListenerCount(), 0);
  assert.equal(harnessB.documentListenerCount(), 0);

  harnessB.advanceTimers(3000);
  assert.deepEqual(harnessB.navigations, ['bragi://play?v=HBuKgYt4aeM']);
});

test('listen.js skips DOWNLOAD_URL fallback if !document.hasFocus() or document.hidden at timer expiration', async () => {
  const harnessNoFocus = runListenPage('?v=HBuKgYt4aeM');
  await harnessNoFocus.flush();
  harnessNoFocus.click('ls-bragi');
  harnessNoFocus.setHasFocus(false);
  harnessNoFocus.advanceTimers(2500);
  assert.deepEqual(harnessNoFocus.navigations, ['bragi://play?v=HBuKgYt4aeM']);
  assert.equal(harnessNoFocus.pendingTimerCount(), 0);
  assert.equal(harnessNoFocus.windowListenerCount(), 0);
  assert.equal(harnessNoFocus.documentListenerCount(), 0);

  const harnessHidden = runListenPage('?v=HBuKgYt4aeM');
  await harnessHidden.flush();
  harnessHidden.click('ls-bragi');
  harnessHidden.setHidden(true);
  harnessHidden.advanceTimers(2500);
  assert.deepEqual(harnessHidden.navigations, ['bragi://play?v=HBuKgYt4aeM']);
  assert.equal(harnessHidden.pendingTimerCount(), 0);
  assert.equal(harnessHidden.windowListenerCount(), 0);
  assert.equal(harnessHidden.documentListenerCount(), 0);
});

test('listen.js deduplicates rapid double-click on #ls-bragi without leaking timers or listeners', async () => {
  const harness = runListenPage('?v=HBuKgYt4aeM');
  await harness.flush();

  harness.click('ls-bragi');
  assert.deepEqual(harness.navigations, ['bragi://play?v=HBuKgYt4aeM']);
  assert.equal(harness.pendingTimerCount(), 1);
  assert.equal(harness.windowListenerCount('blur'), 1);
  assert.equal(harness.windowListenerCount('pagehide'), 1);
  assert.equal(harness.documentListenerCount('visibilitychange'), 1);

  harness.advanceTimers(1000);
  harness.click('ls-bragi');
  assert.deepEqual(harness.navigations, [
    'bragi://play?v=HBuKgYt4aeM',
    'bragi://play?v=HBuKgYt4aeM',
  ]);
  assert.equal(harness.pendingTimerCount(), 1);
  assert.equal(harness.windowListenerCount('blur'), 1);
  assert.equal(harness.windowListenerCount('pagehide'), 1);
  assert.equal(harness.documentListenerCount('visibilitychange'), 1);

  // At t=2500 (first click's original deadline), fallback must not fire.
  harness.advanceTimers(1500);
  assert.equal(harness.navigations.length, 2);
  assert.equal(harness.pendingTimerCount(), 1);

  // At t=3500 (2500ms after second click), single fallback fires and cleans up.
  harness.advanceTimers(1000);
  assert.deepEqual(harness.navigations, [
    'bragi://play?v=HBuKgYt4aeM',
    'bragi://play?v=HBuKgYt4aeM',
    'https://github.com/d0tf/bragi/releases/latest',
  ]);
  assert.equal(harness.pendingTimerCount(), 0);
  assert.equal(harness.windowListenerCount(), 0);
  assert.equal(harness.documentListenerCount(), 0);
});

test('listen.js classifies OLAK5uy_ list IDs as Album while keeping playlist YTM/deep-link URLs and PL... as Playlist', () => {
  const albumHarness = runListenPage('?list=OLAK5uy_abc123&si=tracker');
  assert.equal(albumHarness.$('ls-type').textContent, 'Album');
  assert.equal(albumHarness.$('ls-title').textContent, 'YouTube Music Album');
  assert.equal(albumHarness.document.title, 'YouTube Music Album — Listen on Bragi');
  assert.equal(albumHarness.$('ls-ytm').href, 'https://music.youtube.com/playlist?list=OLAK5uy_abc123');
  assert.equal(albumHarness.fetchCalls.length, 0);

  albumHarness.click('ls-bragi');
  assert.deepEqual(albumHarness.navigations, ['bragi://play?list=OLAK5uy_abc123']);

  albumHarness.click('ls-share');
  assert.deepEqual(albumHarness.copiedTexts, ['https://bragi.teamtom.club/listen?list=OLAK5uy_abc123']);

  const playlistHarness = runListenPage('?list=PLabc123_XYZ');
  assert.equal(playlistHarness.$('ls-type').textContent, 'Playlist');
  assert.equal(playlistHarness.$('ls-title').textContent, 'YouTube Music Playlist');
  assert.equal(playlistHarness.$('ls-ytm').href, 'https://music.youtube.com/playlist?list=PLabc123_XYZ');
});

test('listen.js #ls-share copies canonical tracker-free /listen URL, preserves preview origin, and falls back on file://', () => {
  const canonicalHarness = runListenPage('?v=HBuKgYt4aeM&si=tracker&utm_source=x&foo=bar');
  canonicalHarness.click('ls-share');
  assert.deepEqual(canonicalHarness.copiedTexts, ['https://bragi.teamtom.club/listen?v=HBuKgYt4aeM']);
  assert.equal(canonicalHarness.$('ls-ytm').href, 'https://music.youtube.com/watch?v=HBuKgYt4aeM');

  const previewHarness = runListenPage('?v=HBuKgYt4aeM&si=tracker', {
    origin: 'https://preview.example.com',
    pathname: '/listen',
  });
  previewHarness.click('ls-share');
  assert.deepEqual(previewHarness.copiedTexts, ['https://preview.example.com/listen?v=HBuKgYt4aeM']);

  for (const origin of ['null', 'file://']) {
    const fileHarness = runListenPage('?v=HBuKgYt4aeM&si=tracker', {
      origin,
      pathname: '/D:/Personal/bragi/landing-page/listen.html',
    });
    fileHarness.click('ls-share');
    assert.deepEqual(fileHarness.copiedTexts, ['https://bragi.teamtom.club/listen?v=HBuKgYt4aeM']);
  }

  const touchHarness = runListenPage('?v=HBuKgYt4aeM&si=tracker', {
    coarsePointer: true,
    share: () => Promise.resolve(),
  });
  touchHarness.click('ls-share');
  assert.deepEqual(
    touchHarness.shareCalls.map((call) => ({ title: call.title, url: call.url })),
    [{ title: 'Loading track', url: 'https://bragi.teamtom.club/listen?v=HBuKgYt4aeM' }]
  );
});

// ---------------------------------------------------------------------------
// 6. Plan 071 strict CSP, /listen Referrer-Policy, and zero inline-style tests
// ---------------------------------------------------------------------------

test('vercel.json CSP forbids unsafe-inline, unsafe-eval, and data: with strict style-src and img-src', () => {
  const config = JSON.parse(readFileSync(join(ROOT, 'vercel.json'), 'utf8'));
  const globalRule = (config.headers || []).find((rule) => rule.source === '/(.*)');
  assert.ok(globalRule, 'Missing /(.*) header rule');
  const globalHeaders = new Map(
    globalRule.headers.map((h) => [h.key.toLowerCase(), h.value])
  );

  const csp = globalHeaders.get('content-security-policy') || '';
  assert.ok(csp.length > 0, 'Missing Content-Security-Policy header');
  assert.equal(/'unsafe-inline'/i.test(csp), false, `CSP must not allow 'unsafe-inline': ${csp}`);
  assert.equal(/'unsafe-eval'/i.test(csp), false, `CSP must not allow 'unsafe-eval': ${csp}`);
  assert.equal(/\bdata:/i.test(csp), false, `CSP must not allow data: sources: ${csp}`);

  const directives = new Map();
  for (const part of csp.split(';')) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    const match = trimmed.match(/^([a-z0-9-]+)\s*(.*)$/i);
    if (match) directives.set(match[1].toLowerCase(), match[2].trim());
  }

  assert.equal(directives.get('style-src'), "'self'");
  assert.equal(directives.get('img-src'), "'self' https://i.ytimg.com");
  assert.match(directives.get('script-src') || '', /^'self' 'sha256-[^']+'$/);
});

test('vercel.json /listen header block appears after /(.*) and sets Referrer-Policy: no-referrer while keeping X-Robots-Tag', () => {
  const config = JSON.parse(readFileSync(join(ROOT, 'vercel.json'), 'utf8'));
  const rules = config.headers || [];
  const globalIndex = rules.findIndex((rule) => rule.source === '/(.*)');
  const listenIndex = rules.findIndex((rule) => rule.source === '/listen');
  assert.ok(globalIndex !== -1, 'Missing /(.*) header rule');
  assert.ok(listenIndex !== -1, 'Missing /listen header rule');
  assert.ok(
    listenIndex > globalIndex,
    '/listen header rule must appear after /(.*) so Referrer-Policy: no-referrer overrides global Referrer-Policy'
  );

  const listenHeaders = new Map(
    rules[listenIndex].headers.map((h) => [h.key.toLowerCase(), h.value])
  );

  assert.equal(listenHeaders.get('referrer-policy'), 'no-referrer');
  assert.equal(listenHeaders.get('x-robots-tag'), 'noindex, nofollow, noarchive');
});

test('HTML pages contain zero inline style= attributes or <style> tags and site assets contain no data: URIs', () => {
  const htmlPages = ['index.html', 'listen.html', '404.html'];
  for (const page of htmlPages) {
    const rawHtml = readFileSync(join(ROOT, page), 'utf8');
    assert.equal(/<style\b/i.test(rawHtml), false, `${page}: unexpected <style> tag`);
    assert.equal(/(?<![-\w])style\s*=/i.test(rawHtml), false, `${page}: unexpected inline style= attribute`);
    assert.equal(/\bdata:/i.test(rawHtml), false, `${page}: unexpected data: URI`);
  }

  for (const relPath of ['css/main.css', 'css/listen.css', 'js/main.js', 'js/listen.js']) {
    const content = readFileSync(join(ROOT, relPath), 'utf8');
    assert.equal(/\bdata:/i.test(content), false, `${relPath}: unexpected data: URI`);
  }
});

test('listen.html #ls-card starts hidden with CSS support, and index.html .v-eq durations live in main.css', () => {
  const listenHtml = readFileSync(join(ROOT, 'listen.html'), 'utf8');
  const lsCardTag = listenHtml.match(/<article\b[^>]*\bid\s*=\s*["']ls-card["'][^>]*>/i)?.[0];
  assert.ok(lsCardTag, 'listen.html: missing #ls-card <article>');
  assert.match(lsCardTag, /(?<![-\w])hidden(?=\s|>|=)/i, 'listen.html: #ls-card must have hidden attribute');
  assert.match(listenHtml, /<noscript>[\s\S]*?<p class="ls-noscript">[\s\S]*?<\/noscript>/i);

  const listenCss = readFileSync(join(ROOT, 'css', 'listen.css'), 'utf8');
  assert.match(listenCss, /\.ls-card\[hidden\]\s*\{\s*display:\s*none;\s*\}/);

  const indexHtml = readFileSync(join(ROOT, 'index.html'), 'utf8');
  const eqBlock = indexHtml.match(/<div class="visual v-eq"[^>]*>([\s\S]*?)<\/div>/)?.[1];
  assert.ok(eqBlock, 'index.html: missing .v-eq container');
  const eqSpans = eqBlock.match(/<span><\/span>/g) || [];
  assert.equal(eqSpans.length, 10, 'index.html: expected 10 plain <span></span> bars inside .v-eq');

  const mainCss = readFileSync(join(ROOT, 'css', 'main.css'), 'utf8');
  assert.match(mainCss, /\.v-eq span\s*\{\s*animation:\s*eq var\(--d\)/);
  for (let i = 1; i <= 10; i++) {
    const expectedMs = 610 + i * 90;
    const ruleRe = new RegExp(`\\.v-eq span:nth-child\\(${i}\\)\\s*\\{\\s*--d:\\s*${expectedMs}ms;\\s*\\}`);
    assert.match(mainCss, ruleRe, `css/main.css: missing .v-eq span:nth-child(${i}) --d: ${expectedMs}ms`);
  }
});

test('listen.js handles valid, collection, and invalid links cleanly when #ls-card starts hidden', async () => {
  const trackHarness = runListenPage('?v=HBuKgYt4aeM', {
    cardInitiallyHidden: true,
    oembed: {
      ok: true,
      status: 200,
      data: {
        title: 'Nights',
        author_name: 'Frank Ocean - Topic',
        provider_name: 'YouTube',
      },
    },
  });
  assert.equal(trackHarness.$('ls-card').hidden, false);
  assert.equal(trackHarness.$('ls-invalid').hidden, true);
  await trackHarness.flush();
  trackHarness.triggerImgLoad(480);
  assert.equal(trackHarness.$('ls-card').classList.contains('is-loading'), false);
  assert.equal(trackHarness.$('ls-card').hasAttribute('aria-busy'), false);
  assert.equal(trackHarness.$('ls-img').hidden, false);

  const albumHarness = runListenPage('?list=OLAK5uy_abc123', { cardInitiallyHidden: true });
  assert.equal(albumHarness.$('ls-card').hidden, false);
  assert.equal(albumHarness.$('ls-invalid').hidden, true);
  assert.equal(albumHarness.$('ls-type').textContent, 'Album');

  for (const badSearch of ['', '?v=bad']) {
    const invalidHarness = runListenPage(badSearch, { cardInitiallyHidden: true });
    assert.equal(invalidHarness.$('ls-card').hidden, true);
    assert.equal(invalidHarness.$('ls-card').hasAttribute('aria-busy'), false);
    assert.equal(invalidHarness.$('ls-invalid').hidden, false);
  }
});

test('index.html JSON-LD blocks are valid JSON and contain no stale lyrics timing-nudge copy', () => {
  const indexHtml = readFileSync(join(ROOT, 'index.html'), 'utf8');
  assert.equal(/nudge the timing/i.test(indexHtml), false, 'index.html still mentions stale "nudge the timing" copy');

  const ldMatches = [...indexHtml.matchAll(/<script\s+type=["']application\/ld\+json["'][^>]*>([\s\S]*?)<\/script>/gi)];
  assert.ok(ldMatches.length >= 2, `Expected at least 2 JSON-LD blocks in index.html, found ${ldMatches.length}`);

  let faqSchema = null;
  for (const match of ldMatches) {
    const parsed = JSON.parse(match[1]);
    if (parsed['@type'] === 'FAQPage') faqSchema = parsed;
  }
  assert.ok(faqSchema, 'index.html: missing FAQPage JSON-LD block');

  const lyricsFaq = faqSchema.mainEntity.find((item) => item.name === 'Where do the synced lyrics come from?');
  assert.ok(lyricsFaq, 'index.html: missing synced lyrics FAQ entry in JSON-LD');
  assert.match(
    lyricsFaq.acceptedAnswer.text,
    /switch between LRCLIB and YouTube Music, toggle romanization, or enable an ambient music video backdrop\./
  );
  assert.match(
    indexHtml,
    /Switch providers or toggle romanization right from the lyrics stage\./
  );
});

test('prerender-ascii.mjs uses isolated node:vm runInNewContext instead of new Function/eval', () => {
  const script = readFileSync(join(ROOT, 'scripts', 'prerender-ascii.mjs'), 'utf8');
  assert.equal(/\bnew\s+Function\s*\(/.test(script), false, 'prerender-ascii.mjs must not use new Function()');
  assert.equal(/\beval\s*\(/.test(script), false, 'prerender-ascii.mjs must not use eval()');
  assert.match(script, /from\s+['"]node:vm['"]/);
  assert.match(script, /\brunInNewContext\s*\(/);
  assert.match(script, /timeout\s*:\s*1000/);
});

function runMainPage({
  initialHash = '',
  reduceMotion = false,
  hasIntersectionObserver = true,
  withHeroAscii = false,
  prerenderedAscii = false,
  withDlMenus = false,
  innerHeight = 800,
} = {}) {
  const mainJs = readFileSync(join(ROOT, 'js', 'main.js'), 'utf8');
  const detailsById = new Map([
    ['faq-privacy', { id: 'faq-privacy', tagName: 'DETAILS', open: false }],
    ['faq-free', { id: 'faq-free', tagName: 'DETAILS', open: false }],
    ['features', { id: 'features', tagName: 'SECTION', open: false }],
  ]);

  const revealTarget = { classList: makeClassList() };
  const windowEmitter = makeEmitter();
  const documentEmitter = makeEmitter();

  let now = 0;
  let nextTimerId = 1;
  const timers = new Map();

  function setTimeoutMock(fn, delay = 0) {
    const id = nextTimerId++;
    timers.set(id, { id, fn, runAt: now + Math.max(0, Number(delay) || 0) });
    return id;
  }

  function clearTimeoutMock(id) {
    timers.delete(id);
  }

  function advanceTimers(ms) {
    const target = now + Math.max(0, Number(ms) || 0);
    while (true) {
      let earliest = null;
      for (const timer of timers.values()) {
        if (
          timer.runAt <= target &&
          (!earliest ||
            timer.runAt < earliest.runAt ||
            (timer.runAt === earliest.runAt && timer.id < earliest.id))
        ) {
          earliest = timer;
        }
      }
      if (!earliest) break;
      timers.delete(earliest.id);
      now = earliest.runAt;
      earliest.fn();
    }
    now = target;
  }

  let docHidden = false;
  let activeElement = null;

  const heroPreNodes = withHeroAscii
    ? [0, 1, 2].map(() => {
        const pre = {
          firstChild: prerenderedAscii ? { nodeValue: 'prerendered-frame' } : null,
          appendChild(node) {
            this.firstChild = node;
            return node;
          },
        };
        return pre;
      })
    : [];

  const heroAscii = withHeroAscii
    ? {
        querySelectorAll(selector) {
          return selector === 'pre' ? heroPreNodes : [];
        },
      }
    : null;

  function makeDlMenu(opts = {}) {
    const rootEmitter = makeEmitter();
    const toggleEmitter = makeEmitter();
    const toggleAttrs = { 'aria-expanded': 'false' };

    const toggle = {
      focus() {
        activeElement = toggle;
      },
      setAttribute(name, value) {
        toggleAttrs[name] = String(value);
      },
      getAttribute(name) {
        return Object.prototype.hasOwnProperty.call(toggleAttrs, name) ? toggleAttrs[name] : null;
      },
      addEventListener(type, fn, options) {
        toggleEmitter.addEventListener(type, fn, options);
      },
      _dispatch(type, ev) {
        toggleEmitter.dispatch(type, ev);
      },
    };

    const items = [0, 1].map((idx) => {
      const item = {
        id: `dl-item-${idx}`,
        focus() {
          activeElement = item;
        },
      };
      return item;
    });

    const menu = {
      hidden: true,
      querySelectorAll(selector) {
        return selector === 'a[role="menuitem"]' ? items : [];
      },
      getBoundingClientRect() {
        return opts.menuRect ?? { top: 100, bottom: 200, height: 100 };
      },
    };

    const root = {
      classList: makeClassList(),
      querySelector(selector) {
        if (selector === '.dl-toggle') return toggle;
        if (selector === '.dl-menu') return menu;
        return null;
      },
      getBoundingClientRect() {
        return opts.rootRect ?? { top: 50, bottom: 90, height: 40 };
      },
      contains(target) {
        return target === root || target === toggle || target === menu || items.includes(target);
      },
      addEventListener(type, fn, options) {
        rootEmitter.addEventListener(type, fn, options);
      },
      _dispatch(type, ev) {
        rootEmitter.dispatch(type, ev);
      },
    };

    return { root, toggle, menu, items };
  }

  const dlMenus = withDlMenus
    ? [
        makeDlMenu(),
        makeDlMenu({
          rootRect: { top: 680, bottom: 720, height: 40 },
          menuRect: { top: 724, bottom: 860, height: 136 },
        }),
      ]
    : [];

  const observers = [];
  const location = { hash: initialHash };
  const document = {
    get hidden() {
      return docHidden;
    },
    get activeElement() {
      return activeElement;
    },
    readyState: 'complete',
    createTextNode(value) {
      return { nodeValue: String(value) };
    },
    querySelector(selector) {
      if (selector === '.hero-ascii') return heroAscii;
      return null;
    },
    querySelectorAll(selector) {
      if (selector === '[data-reveal]') return [revealTarget];
      if (selector === '[data-dl]') return dlMenus.map((m) => m.root);
      return [];
    },
    getElementById(id) {
      return detailsById.get(id) || null;
    },
    addEventListener(type, fn, options) {
      documentEmitter.addEventListener(type, fn, options);
    },
  };

  const sandbox = {
    location,
    document,
    innerHeight,
    setTimeout: setTimeoutMock,
    clearTimeout: clearTimeoutMock,
    matchMedia(query) {
      return { matches: query.includes('prefers-reduced-motion') ? reduceMotion : false };
    },
    addEventListener(type, fn, options) {
      windowEmitter.addEventListener(type, fn, options);
    },
  };
  if (hasIntersectionObserver) {
    sandbox.IntersectionObserver = class FakeIntersectionObserver {
      constructor(cb) {
        this._cb = cb;
        this._targets = [];
        observers.push(this);
      }
      observe(target) {
        this._targets.push(target);
      }
      unobserve() {}
    };
  }
  sandbox.window = sandbox;

  vm.runInNewContext(mainJs, sandbox, { filename: 'js/main.js', timeout: 1000 });

  return {
    location,
    revealTarget,
    heroPreNodes,
    dlMenus,
    pendingTimerCount() {
      return timers.size;
    },
    advanceTimers,
    setHidden(nextHidden) {
      docHidden = Boolean(nextHidden);
      documentEmitter.dispatch('visibilitychange', { type: 'visibilitychange' });
    },
    triggerHeroIntersect(isIntersecting) {
      for (const obs of observers) {
        if (heroAscii && obs._targets.includes(heroAscii)) {
          obs._cb([{ target: heroAscii, isIntersecting, boundingClientRect: { top: 0 } }]);
        }
      }
    },
    clickToggle(idx) {
      dlMenus[idx].toggle._dispatch('click', { type: 'click', target: dlMenus[idx].toggle });
    },
    keydownMenu(idx, key, targetOverride) {
      let prevented = false;
      const ev = {
        type: 'keydown',
        key,
        target: targetOverride ?? activeElement ?? dlMenus[idx].toggle,
        preventDefault() {
          prevented = true;
        },
      };
      dlMenus[idx].root._dispatch('keydown', ev);
      return prevented;
    },
    focusoutMenu(idx, relatedTarget) {
      dlMenus[idx].root._dispatch('focusout', { type: 'focusout', relatedTarget });
    },
    clickDocument(target) {
      documentEmitter.dispatch('click', { type: 'click', target });
    },
    getActiveElement() {
      return activeElement;
    },
    getEl(id) {
      return detailsById.get(id);
    },
    triggerHashChange(newHash) {
      location.hash = newHash;
      windowEmitter.dispatch('hashchange');
    },
    clickHashLink(href) {
      const link = {
        getAttribute(name) {
          return name === 'href' ? href : null;
        },
      };
      documentEmitter.dispatch('click', {
        target: {
          closest(selector) {
            return selector === 'a[href^="#"]' && href.startsWith('#') ? link : null;
          },
        },
      });
    },
  };
}

test('main.js auto-opens targeted <details> on initial hash, hashchange, and repeat anchor clicks', () => {
  for (const mode of [
    { reduceMotion: false, hasIntersectionObserver: true },
    { reduceMotion: true, hasIntersectionObserver: false },
  ]) {
    const page = runMainPage({ initialHash: '#faq-privacy', ...mode });

    assert.equal(page.getEl('faq-privacy').open, true, 'initial #faq-privacy should open');
    assert.equal(page.getEl('faq-free').open, false, 'unrelated #faq-free should stay closed');

    if (mode.reduceMotion || !mode.hasIntersectionObserver) {
      assert.equal(page.revealTarget.classList.contains('is-in'), true);
    }

    // Navigating to a different FAQ hash opens it
    page.triggerHashChange('#faq-free');
    assert.equal(page.getEl('faq-free').open, true, 'hashchange to #faq-free should open');

    // Non-<details> target is untouched
    page.triggerHashChange('#features');
    assert.equal(page.getEl('features').open, false, 'non-<details> target must not be opened');

    // Re-clicking an anchor for the current hash still re-opens a closed <details>
    page.location.hash = '#faq-privacy';
    page.getEl('faq-privacy').open = false;
    page.clickHashLink('#faq-privacy');
    assert.equal(page.getEl('faq-privacy').open, true, 'repeat click on #faq-privacy link should re-open');
  }
});

test('index.html Windows download CTAs point directly to the stable latest Bragi-setup.exe asset', () => {
  const indexHtml = readFileSync(join(ROOT, 'index.html'), 'utf8');
  const directUrl = 'https://github.com/d0tf/bragi/releases/latest/download/Bragi-setup.exe';
  const matches = indexHtml.split(directUrl).length - 1;
  assert.equal(matches, 5, `Expected 5 direct Bragi-setup.exe links (JSON-LD + 2 primary CTAs + 2 Windows menu items), found ${matches}`);
  assert.match(indexHtml, /href="https:\/\/github\.com\/d0tf\/bragi\/releases"/);
});

test('main.js [data-dl] split-button menus handle keyboard navigation, upward flip, Escape, and outside click', () => {
  const page = runMainPage({ withDlMenus: true, innerHeight: 800 });
  const [first, second] = page.dlMenus;

  assert.equal(first.menu.hidden, true);
  assert.equal(first.toggle.getAttribute('aria-expanded'), 'false');

  // ArrowDown on toggle opens menu and focuses first menuitem
  assert.equal(page.keydownMenu(0, 'ArrowDown', first.toggle), true);
  assert.equal(first.menu.hidden, false);
  assert.equal(first.toggle.getAttribute('aria-expanded'), 'true');
  assert.equal(page.getActiveElement(), first.items[0]);
  assert.equal(first.root.classList.contains('is-up'), false);

  // ArrowDown moves to second item; ArrowDown again wraps to first; ArrowUp wraps to last
  assert.equal(page.keydownMenu(0, 'ArrowDown'), true);
  assert.equal(page.getActiveElement(), first.items[1]);
  assert.equal(page.keydownMenu(0, 'ArrowDown'), true);
  assert.equal(page.getActiveElement(), first.items[0]);
  assert.equal(page.keydownMenu(0, 'ArrowUp'), true);
  assert.equal(page.getActiveElement(), first.items[1]);

  // Escape closes menu and restores focus to toggle
  assert.equal(page.keydownMenu(0, 'Escape'), true);
  assert.equal(first.menu.hidden, true);
  assert.equal(first.toggle.getAttribute('aria-expanded'), 'false');
  assert.equal(page.getActiveElement(), first.toggle);

  // Opening second menu near viewport bottom flips upward ('is-up') and closes first when open
  page.clickToggle(0);
  assert.equal(first.menu.hidden, false);
  page.clickToggle(1);
  assert.equal(first.menu.hidden, true);
  assert.equal(second.menu.hidden, false);
  assert.equal(second.root.classList.contains('is-up'), true);

  // Outside click closes open menu
  page.clickDocument({ id: 'outside-node' });
  assert.equal(second.menu.hidden, true);
  assert.equal(second.toggle.getAttribute('aria-expanded'), 'false');

  // Focusout outside root closes open menu
  page.clickToggle(0);
  assert.equal(first.menu.hidden, false);
  page.focusoutMenu(0, { id: 'external-focus' });
  assert.equal(first.menu.hidden, true);
});

test('main.js .hero-ascii animates frames, honors reduced-motion, and pauses when hidden or off-screen', () => {
  // 1. Reduced-motion draws frame 0 once and schedules zero animation timers
  const reduced = runMainPage({ withHeroAscii: true, reduceMotion: true });
  assert.ok(reduced.heroPreNodes[0].firstChild.nodeValue.length > 0);
  assert.equal(reduced.pendingTimerCount(), 0);

  // 2. Active motion draws frame 0, starts animation after idle callback, and pauses on hidden / off-screen
  const animated = runMainPage({
    withHeroAscii: true,
    prerenderedAscii: true,
    reduceMotion: false,
  });
  assert.equal(animated.heroPreNodes[0].firstChild.nodeValue, 'prerendered-frame');
  // Idle callback scheduled at +1ms
  assert.equal(animated.pendingTimerCount(), 1);
  animated.advanceTimers(1);
  assert.equal(animated.pendingTimerCount(), 1);

  // Advance one 90ms frame cadence -> updates ASCII text nodes
  animated.advanceTimers(90);
  const frame1 = animated.heroPreNodes[0].firstChild.nodeValue;
  assert.notEqual(frame1, 'prerendered-frame');
  assert.equal(animated.pendingTimerCount(), 1);

  // Hidden tab stops pending timer and freezes frame
  animated.setHidden(true);
  assert.equal(animated.pendingTimerCount(), 0);
  animated.advanceTimers(300);
  assert.equal(animated.heroPreNodes[0].firstChild.nodeValue, frame1);

  // Restoring visibility resumes animation
  animated.setHidden(false);
  assert.equal(animated.pendingTimerCount(), 1);
  animated.advanceTimers(90);
  const frame2 = animated.heroPreNodes[0].firstChild.nodeValue;
  assert.notEqual(frame2, frame1);

  // IntersectionObserver leaving viewport stops animation; re-entering resumes it
  animated.triggerHeroIntersect(false);
  assert.equal(animated.pendingTimerCount(), 0);
  animated.advanceTimers(300);
  assert.equal(animated.heroPreNodes[0].firstChild.nodeValue, frame2);

  animated.triggerHeroIntersect(true);
  assert.equal(animated.pendingTimerCount(), 1);
});
