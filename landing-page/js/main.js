/* Bragi landing page — vanilla JS, no dependencies.
   1. Hero ASCII aurora (animated text field)
   2. Download split-button menus ([data-dl])
   3. Reveal-on-scroll for [data-reveal] elements
   OS detection itself lives in the inline <head> script (sets <html data-os>). */
(function () {
  'use strict';

  var reduceMotion = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  /* 1. Hero ASCII aurora ------------------------------------------------- */
  var RAMP = ' .,:-=+*#%@';
  var COLS = 260;
  var ROWS = 26;
  var STEP = 0.06;   // time advance per frame
  var FRAME_MS = 90; // frame cadence

  function hash(x, y) {
    var n = Math.sin(x * 127.1 + y * 311.7) * 43758.5453;
    return n - Math.floor(n);
  }

  // Returns three layered strings: faint base, dense highlights, accent sparks.
  function field(t) {
    var A = '', B = '', C = '';
    var last = RAMP.length - 1;
    var spark = Math.floor(t * 2);
    for (var y = 0; y < ROWS; y++) {
      var v = y / ROWS;
      for (var x = 0; x < COLS; x++) {
        var u = x / COLS;
        var c1 = 0.40 + 0.15 * Math.sin(u * 4.2 + t * 0.55) + 0.06 * Math.sin(u * 11 - t * 0.9);
        var c2 = 0.62 + 0.10 * Math.sin(u * 3.1 - t * 0.4 + 2);
        var d1 = (v - c1) / 0.17, d2 = (v - c2) / 0.10;
        var b1 = Math.exp(-d1 * d1), b2 = Math.exp(-d2 * d2) * 0.65;
        var curtain = 0.72 + 0.28 * Math.sin(u * 37 + Math.sin(u * 5 + t) * 2 + v * 3);
        var val = Math.min(1, (b1 + b2) * curtain);
        var ch = RAMP[Math.min(last, Math.floor(val * RAMP.length))];
        if (val > 0.82 && hash(x + spark, y) < 0.09) { A += ' '; B += ' '; C += ch === ' ' ? '*' : ch; }
        else if (val > 0.62) { A += ' '; B += ch; C += ' '; }
        else { A += ch; B += ' '; C += ' '; }
      }
      A += '\n'; B += '\n'; C += '\n';
    }
    return [A, B, C];
  }

  var hero = document.querySelector('.hero-ascii');
  if (hero) {
    // Frame 0 is pre-rendered in index.html (so it paints without JS); reuse those text nodes.
    var nodes = Array.prototype.map.call(hero.querySelectorAll('pre'), function (pre) {
      if (!pre.firstChild) pre.appendChild(document.createTextNode(''));
      return pre.firstChild;
    });
    var prerendered = nodes.length && nodes[0].nodeValue.length > 0;
    var t = 0;
    var timer = 0;
    var inView = true;

    var draw = function () {
      var layers = field(t);
      for (var i = 0; i < nodes.length; i++) nodes[i].nodeValue = layers[i];
    };

    var tick = function () {
      timer = 0;
      t += STEP;
      draw();
      schedule();
    };

    var schedule = function () {
      if (!timer && inView && !document.hidden) timer = setTimeout(tick, FRAME_MS);
    };

    var stop = function () {
      if (timer) { clearTimeout(timer); timer = 0; }
    };

    if (!prerendered) draw();

    if (!reduceMotion) {
      var start = function () {
        if ('IntersectionObserver' in window) {
          new IntersectionObserver(function (entries) {
            inView = entries[0].isIntersecting;
            if (inView) schedule(); else stop();
          }).observe(hero);
        }
        document.addEventListener('visibilitychange', function () {
          if (document.hidden) stop(); else schedule();
        });
        schedule();
      };
      // Keep the animation loop out of the critical loading path.
      var idle = window.requestIdleCallback || function (cb) { return setTimeout(cb, 1); };
      if (document.readyState === 'complete') idle(start);
      else window.addEventListener('load', function () { idle(start); }, { once: true });
    }
  }

  /* 2. Download split-button menus ---------------------------------------- */
  var openMenu = null;

  function closeMenu(focusToggle) {
    if (!openMenu) return;
    var m = openMenu;
    openMenu = null;
    m.menu.hidden = true;
    m.toggle.setAttribute('aria-expanded', 'false');
    if (focusToggle) m.toggle.focus();
  }

  Array.prototype.forEach.call(document.querySelectorAll('[data-dl]'), function (root) {
    var toggle = root.querySelector('.dl-toggle');
    var menu = root.querySelector('.dl-menu');
    if (!toggle || !menu) return;
    var items = Array.prototype.slice.call(menu.querySelectorAll('a[role="menuitem"]'));
    var self = { root: root, toggle: toggle, menu: menu };

    function open() {
      if (openMenu) closeMenu(false);
      menu.hidden = false;
      // Flip upwards when there isn't room below.
      root.classList.remove('is-up');
      var r = menu.getBoundingClientRect();
      if (r.bottom > window.innerHeight && root.getBoundingClientRect().top > r.height + 16) root.classList.add('is-up');
      toggle.setAttribute('aria-expanded', 'true');
      openMenu = self;
      if (items[0]) items[0].focus();
    }

    toggle.addEventListener('click', function () {
      if (openMenu === self) closeMenu(false); else open();
    });

    root.addEventListener('keydown', function (e) {
      if (e.key === 'Escape' && openMenu === self) { e.preventDefault(); closeMenu(true); return; }
      if (e.key === 'ArrowDown' && e.target === toggle && openMenu !== self) { e.preventDefault(); open(); return; }
      if (openMenu !== self || (e.key !== 'ArrowDown' && e.key !== 'ArrowUp')) return;
      e.preventDefault();
      var i = items.indexOf(document.activeElement);
      var next = e.key === 'ArrowDown' ? i + 1 : i - 1;
      items[(next + items.length) % items.length].focus();
    });

    root.addEventListener('focusout', function (e) {
      if (openMenu === self && !root.contains(e.relatedTarget)) closeMenu(false);
    });
  });

  document.addEventListener('click', function (e) {
    if (openMenu && !openMenu.root.contains(e.target)) closeMenu(false);
  });

  /* 3. Reveal on scroll -------------------------------------------------- */
  var targets = document.querySelectorAll('[data-reveal]');
  if (!('IntersectionObserver' in window) || reduceMotion) {
    for (var i = 0; i < targets.length; i++) targets[i].classList.add('is-in');
  } else {
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        // Also reveal anything already above the viewport (e.g. after landing on #faq).
        if (!entry.isIntersecting && entry.boundingClientRect.top > 0) return;
        entry.target.classList.add('is-in');
        io.unobserve(entry.target);
      });
    }, { rootMargin: '0px 0px -12% 0px' });
    for (var j = 0; j < targets.length; j++) io.observe(targets[j]);
  }

  /* 4. Open targeted <details> on hash navigation ------------------------ */
  function openHashDetails() {
    var hash = location.hash;
    if (!hash || hash.length < 2) return;
    var el = document.getElementById(hash.slice(1));
    if (el && el.tagName === 'DETAILS') el.open = true;
  }
  openHashDetails();
  window.addEventListener('hashchange', openHashDetails);
  document.addEventListener('click', function (e) {
    var link = e.target && e.target.closest ? e.target.closest('a[href^="#"]') : null;
    if (!link) return;
    var id = (link.getAttribute('href') || '').slice(1);
    var target = id && document.getElementById(id);
    if (target && target.tagName === 'DETAILS') target.open = true;
  });
})();
