/* Bragi /listen share page.
 *
 *   /listen?v={videoId}          track (artwork + oEmbed title/artist)
 *   /listen?list={playlistId}    playlist
 *   /listen?browse={browseId}    album / collection
 *   /listen?channel={channelId}  artist
 *
 * Security rules:
 *   - Only the four keys above are read. Every other param (si, feature, pp,
 *     utm_*, …) is dropped and never forwarded.
 *   - IDs must match VIDEO_ID_RE / COLLECTION_ID_RE. Anything else shows the "invalid link" state.
 *   - Nothing from the URL or from oEmbed is ever written as HTML: only
 *     textContent, href, src and setAttribute are used.
 */
(function () {
  'use strict';

  var VIDEO_ID_RE = /^[A-Za-z0-9_-]{11}$/;
  var COLLECTION_ID_RE = /^[A-Za-z0-9_-]{2,64}$/;
  var DOWNLOAD_URL = 'https://github.com/d0tf/bragi/releases/latest';
  var OEMBED_TIMEOUT_MS = 2500;

  // Clicking "Listen on Bragi" tries bragi://play?{key}={id} first and
  // falls back to the download page if the desktop app doesn't take over.
  var DEEP_LINK = true;
  var DEEP_LINK_FALLBACK_MS = 2500;

  var KINDS = {
    v:       { label: 'Track',    title: 'YouTube Music Track',    url: function (id) { return 'https://music.youtube.com/watch?v=' + id; } },
    list:    { label: 'Playlist', title: 'YouTube Music Playlist', url: function (id) { return 'https://music.youtube.com/playlist?list=' + id; } },
    browse:  { label: 'Album',    title: 'YouTube Music Album',    url: function (id) { return 'https://music.youtube.com/browse/' + id; } },
    channel: { label: 'Artist',   title: 'YouTube Music Artist',   url: function (id) { return 'https://music.youtube.com/channel/' + id; } }
  };
  var ORDER = ['v', 'list', 'browse', 'channel'];

  function $(id) { return document.getElementById(id); }

  function parse() {
    var params;
    try { params = new URLSearchParams(location.search); } catch (_e) { return null; }
    for (var i = 0; i < ORDER.length; i++) {
      var key = ORDER[i];
      if (!params.has(key)) continue;
      // The first key present decides the link. An invalid value is not
      // silently skipped in favour of a later key.
      var id = params.get(key) || '';
      var re = key === 'v' ? VIDEO_ID_RE : COLLECTION_ID_RE;
      return re.test(id) ? { key: key, id: id } : null;
    }
    return null;
  }

  // Rewrite the address bar so a re-shared /listen link carries no trackers.
  function cleanAddressBar(link) {
    if (!window.history || !history.replaceState) return;
    var path = location.pathname;
    var clean = link ? path + '?' + link.key + '=' + encodeURIComponent(link.id) : path;
    if (clean !== path + location.search + location.hash) {
      try { history.replaceState(null, '', clean); } catch (_e) { /* ignore */ }
    }
  }

  // Zero-width, invisible filler, variation selector, and bidi control
  // characters can disguise text (e.g. reversed or split domains), so they are
  // stripped from everything checked or shown.
  var HIDDEN_CHARS = /[\u0000-\u001F\u007F\u00AD\u034F\u061C\u180E\u200B-\u200F\u202A-\u202E\u2060-\u2069\u3164\uFE00-\uFE0F\uFEFF\uFFA0]/g;

  function clip(value, max) {
    if (typeof value !== 'string') return '';
    value = value.replace(HIDDEN_CHARS, '').replace(/\s+/g, ' ').trim();
    return value.length > max ? value.slice(0, max - 1) + '…' : value;
  }

  function normalizeForCheck(text) {
    if (typeof text !== 'string') return '';
    if (typeof text.normalize === 'function') text = text.normalize('NFKC');
    return text
      .replace(HIDDEN_CHARS, '')
      .replace(/[\u3002\u2024\uFE52\uFF0E]/g, '.')
      .replace(/[\u2215\u2044\uFF0F]/g, '/')
      .replace(/[\uFE55\uFF1A]/g, ':')
      .replace(/\uFF20/g, '@');
  }

  // oEmbed text is chosen by whoever uploaded the video. Anyone can share
  // /listen?v=<their video>, so a title like "Free Nitro at nitro-gift.xyz"
  // would otherwise appear as a headline on our domain. Text that carries a
  // link, domain, handle or email is never shown; the page falls back to a
  // generic title and hides the thumbnail too.
  var UNSAFE_TEXT = [
    /[a-z][a-z0-9+.-]*:\/\//i,                       // any scheme://
    /\b(?:javascript|mailto):/i,                      // risky schemes without //
    /\bwww\d?\./i,
    /\bxn--[a-z0-9-]{2,}\b/i,                         // punycode labels
    /\b[a-z0-9-]+(?:\.[a-z0-9-]+)*(?:\.|\s?\[\.\]\s?|\s?\(\.\)\s?|\s?\(dot\)\s?)(?:com|net|org|io|gg|xyz|ly|co|me|app|site|link|info|ru|top|club|shop|online|live|cc|tk|ml|ga|cf|gq|to|biz|vip|win|bet|cash|gift|gifts|promo|click|store|pro|fun|icu|cn|in|us|uk|de|id|my|ph|tv|sh|su|ws|lol|best|buzz|rest|cfd|sbs|monster|pw|today|zip|mov|dev|ai|page|cloud|tech)\b/i,
    /\b[a-z0-9-]+(?:\.[a-z0-9-]+)*\s+dot\s+(?:com|net|org|xyz|gg|io|app|site|link|info|ru|shop|online|vip|win|bet|cash|gift|gifts|promo|click|store|icu|tv|lol|buzz|cfd|sbs|monster|zip|mov)\b/i,
    /@[a-z0-9_.]{2,}/i                                // @handles and emails
  ];
  function looksUnsafe(text) {
    if (typeof text !== 'string' || !text) return false;
    var normalized = normalizeForCheck(text);
    for (var i = 0; i < UNSAFE_TEXT.length; i++) if (UNSAFE_TEXT[i].test(normalized)) return true;
    return false;
  }

  function showInvalid() {
    var card = $('ls-card');
    card.hidden = true;
    card.removeAttribute('aria-busy');
    $('ls-invalid').hidden = false;
    document.title = 'Link not valid · Bragi';
  }

  function setMeta(title, artist) {
    var card = $('ls-card');
    var artistEl = $('ls-artist');
    $('ls-title').textContent = title;
    if (artist) {
      artistEl.textContent = artist;
      artistEl.hidden = false;
    } else {
      artistEl.textContent = '';
      artistEl.hidden = true;
    }
    card.classList.remove('is-loading');
    card.removeAttribute('aria-busy');
    document.title = (artist ? title + ' · ' + artist : title) + ' — Listen on Bragi';
  }

  // The thumbnail is shown only once the oEmbed check has passed, because the
  // image is chosen by the uploader too.
  var art = { loaded: false, decided: false, allowed: false };
  function revealArtwork() {
    var img = $('ls-img');
    if (!img || !art.decided) return;
    if (!art.allowed) { img.remove(); return; }
    if (!art.loaded) return;
    img.hidden = false;
    img.parentNode.classList.add('has-img');
  }

  function loadArtwork(id) {
    var img = $('ls-img');
    img.addEventListener('load', function () {
      // ytimg serves a 120×90 grey placeholder for some unknown IDs.
      if (img.naturalWidth && img.naturalWidth < 200) { img.remove(); return; }
      art.loaded = true;
      revealArtwork();
    });
    img.addEventListener('error', function () { img.remove(); });
    img.src = 'https://i.ytimg.com/vi/' + encodeURIComponent(id) + '/hqdefault.jpg';
  }

  function loadTrackMeta(id, fallbackTitle) {
    var done = false;
    function finish(title, artist, allowArt) {
      if (done) return;
      done = true;
      if (looksUnsafe(title) || looksUnsafe(artist)) {
        title = '';
        artist = '';
        allowArt = false;
      }
      setMeta(title || fallbackTitle, artist);
      art.decided = true;
      art.allowed = allowArt;
      revealArtwork();
    }
    if (!window.fetch) { finish('', '', false); return; }
    var controller = window.AbortController ? new AbortController() : null;
    // Hard deadline: the page never stays in the loading state.
    var timer = setTimeout(function () {
      if (controller) controller.abort();
      finish('', '', false);
    }, OEMBED_TIMEOUT_MS);
    var watchUrl = 'https://www.youtube.com/watch?v=' + id;
    var endpoint = 'https://www.youtube.com/oembed?url=' + encodeURIComponent(watchUrl) + '&format=json';

    fetch(endpoint, {
      credentials: 'omit',
      referrerPolicy: 'no-referrer',
      cache: 'force-cache',
      signal: controller ? controller.signal : undefined
    })
      .then(function (res) { if (!res || !res.ok) throw new Error(String(res && res.status)); return res.json(); })
      .then(function (data) {
        clearTimeout(timer);
        if (!data || typeof data !== 'object' || Array.isArray(data) || typeof data.title !== 'string') {
          finish('', '', false);
          return;
        }
        if (data.provider_name && data.provider_name !== 'YouTube') {
          finish('', '', false);
          return;
        }
        var title = clip(data.title, 120);
        if (!title) {
          finish('', '', false);
          return;
        }
        var artist = clip(data.author_name, 80).replace(/\s+-\s+Topic$/, '');
        finish(title, artist, true);
      })
      .catch(function () { clearTimeout(timer); finish('', '', false); });
  }

  // Matches the app's Share action: the clean /listen URL, with a
  // "Link copied" confirmation. Touch devices get the native share sheet.
  function wireShare(cleanUrl) {
    var btn = $('ls-share');
    var label = $('ls-share-label');
    var status = $('ls-status');
    var resetTimer;

    function copied() {
      label.textContent = 'Link copied';
      btn.classList.add('is-copied');
      status.textContent = 'Link copied';
      clearTimeout(resetTimer);
      resetTimer = setTimeout(function () {
        label.textContent = 'Share';
        btn.classList.remove('is-copied');
        status.textContent = '';
      }, 2200);
    }

    function manual() {
      var wrap = $('ls-url-wrap');
      var input = $('ls-url');
      input.value = cleanUrl;
      wrap.hidden = false;
      input.focus();
      input.select();
      status.textContent = 'Clipboard unavailable. The link is selected, press Ctrl+C to copy it.';
    }

    function copy() {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(cleanUrl).then(copied, manual);
      } else {
        manual();
      }
    }

    function useShareSheet() {
      if (typeof navigator.share !== 'function') return false;
      try { return window.matchMedia('(pointer: coarse)').matches; } catch (_e) { return false; }
    }

    btn.addEventListener('click', function () {
      if (!useShareSheet()) { copy(); return; }
      navigator.share({ title: $('ls-title').textContent, url: cleanUrl }).catch(function (err) {
        if (!err || err.name !== 'AbortError') copy(); // cancelled by the user: do nothing
      });
    });
  }

  function wireDeepLink(link) {
    if (!DEEP_LINK) return;
    var btn = $('ls-bragi');
    var pendingTimer = 0;
    var cleanup = null;

    function clearPending() {
      if (pendingTimer) {
        clearTimeout(pendingTimer);
        pendingTimer = 0;
      }
      if (cleanup) {
        cleanup();
        cleanup = null;
      }
    }

    btn.addEventListener('click', function (event) {
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.button !== 0) return;
      event.preventDefault();
      clearPending();

      var left = false;
      function away() {
        left = true;
        clearPending();
      }
      function onVisibilityChange() {
        if (document.hidden) away();
      }

      window.addEventListener('blur', away);
      window.addEventListener('pagehide', away);
      document.addEventListener('visibilitychange', onVisibilityChange);
      cleanup = function () {
        window.removeEventListener('blur', away);
        window.removeEventListener('pagehide', away);
        document.removeEventListener('visibilitychange', onVisibilityChange);
      };

      pendingTimer = setTimeout(function () {
        pendingTimer = 0;
        if (cleanup) {
          cleanup();
          cleanup = null;
        }
        if (!left && !document.hidden && (typeof document.hasFocus !== 'function' || document.hasFocus())) {
          location.href = DOWNLOAD_URL;
        }
      }, DEEP_LINK_FALLBACK_MS);

      location.href = 'bragi://play?' + link.key + '=' + encodeURIComponent(link.id);
    });
  }

  function init() {
    var link = parse();
    cleanAddressBar(link);
    if (!link) { showInvalid(); return; }
    $('ls-card').hidden = false;

    var kind = KINDS[link.key];
    var isAlbumList = link.key === 'list' && link.id.indexOf('OLAK5uy_') === 0;
    var label = isAlbumList ? 'Album' : kind.label;
    var title = isAlbumList ? 'YouTube Music Album' : kind.title;
    var cleanUrl = kind.url(encodeURIComponent(link.id));
    var shareBase = (typeof location.origin === 'string' && /^https?:\/\//i.test(location.origin))
      ? location.origin + location.pathname
      : 'https://bragi.teamtom.club/listen';
    var shareUrl = shareBase + '?' + link.key + '=' + encodeURIComponent(link.id);

    $('ls-type').textContent = label;
    $('ls-ytm').href = cleanUrl;
    $('ls-bragi').href = DOWNLOAD_URL;
    wireShare(shareUrl);
    wireDeepLink(link);

    if (link.key === 'v') {
      loadArtwork(link.id);
      loadTrackMeta(link.id, title);
    } else {
      $('ls-source-info').textContent = 'Bragi isn’t affiliated with YouTube or Google';
      setMeta(title, '');
    }
  }

  init();
})();
