# Bragi landing page

Static marketing site for Bragi, in plain HTML, CSS and JavaScript. There is no build step and no dependencies.

```text
landing-page/
├── index.html            # all markup, meta/SEO tags, JSON-LD
├── css/main.css          # tokens, layout, components, motion
├── js/main.js            # hero ASCII aurora + reveal-on-scroll (~3 KB)
├── assets/
│   ├── fonts/            # Clash Display, Satoshi, Geist Mono (self-hosted woff2)
│   ├── images/app/       # app screenshots, responsive WebP widths
│   ├── images/footer/    # footer art (fjord, 3 widths) with a gentle parallax drift
│   ├── images/og-image.jpg
│   └── icons/            # favicon.svg, apple-touch-icon, manifest icons
├── 404.html              # served by Vercel with a real 404 status (noindex)
├── listen.html           # /listen share page (+ css/listen.css, js/listen.js), noindex
├── robots.txt · sitemap.xml · site.webmanifest
├── vercel.json           # clean URLs, cache + security headers (CSP)
├── .vercelignore         # keeps README.md and scripts/ out of the deploy
└── scripts/
    ├── set-domain.mjs      # point every absolute URL at your domain
    ├── prerender-ascii.mjs # write the aurora's first frame into index, 404 and listen pages
    ├── check-csp.mjs       # keep the CSP hash in sync with the inline <head> script
    └── verify.test.mjs     # zero-dependency node:test suite (run via `node --test`)
```

## Run locally

```sh
npx serve landing-page        # or: python -m http.server -d landing-page
```

`npx serve` doesn't apply the headers in `vercel.json`. To test those, use `vercel dev` from inside `landing-page/`.

## Deploy to Vercel

The absolute URLs (canonical, Open Graph, JSON-LD, robots, sitemap) point at `https://bragi.teamtom.club/`.

1. **Set the domain** (only needed if it changes; an apex domain or a subdomain both work):
   ```sh
   node landing-page/scripts/set-domain.mjs yourdomain.com
   ```
   It rewrites the URLs in `index.html`, `listen.html`, `robots.txt` and `sitemap.xml` (including any leftover placeholder URL), then checks the CSP.
2. **Create the project:** Vercel → Add New → Project → import the repo.
   - **Root Directory: `landing-page`.** The repo root holds the Vite app's own `index.html`, so this setting matters.
   - Framework Preset: **Other**. No build command, output directory `.`.
3. **Domains** (Project → Settings → Domains):
   - **Subdomain** (current setup, `bragi.teamtom.club`): add it, then at the registrar create **CNAME `bragi` → `cname.vercel-dns.com`** (or the target Vercel shows). Remove any old A record, parking or forwarding for that name first. No `www` step is needed.
   - **Apex domain**: add `yourdomain.com` and `www.yourdomain.com`, set `www` to **redirect (308) to `yourdomain.com`**, and point the apex A record at `76.76.21.21`.
   - Vercel issues the HTTPS certificate automatically once DNS resolves to it.
4. **Google Search Console:** add a *Domain* property (verify with the DNS TXT record), then submit `https://yourdomain.com/sitemap.xml`.
5. **Check after deploy:**
   - `curl -I https://yourdomain.com/`: expect `content-security-policy` and `strict-transport-security`.
   - `curl -I https://yourdomain.com/assets/fonts/satoshi.woff2`: expect `cache-control: public, max-age=31536000, immutable`.
   - `https://yourdomain.com/anything`: should show the 404 page.
   - Run [PageSpeed Insights](https://pagespeed.web.dev/) on the live URL.

### Caching and CSP rules to keep in mind
- Everything under `assets/` is cached for a year (`immutable`). **If an image, font or icon changes, give it a new file name** (e.g. `home-1600-v2.webp`) and update the references. HTML, CSS and JS revalidate on every visit, so they update as soon as you deploy.
- The CSP only allows the inline `<head>` script by its hash. After editing that script, run `node landing-page/scripts/check-csp.mjs --fix` to update `vercel.json`. If you skip this, the OS detection is blocked in production.

## Notes for editing

- **Hero ASCII**: `field(t)` in `js/main.js` generates the aurora. Frame 0 is pre-rendered inside the three `<pre class="ascii …">` tags in `index.html`, so it paints without waiting for JS. The 404 page shows the same aurora (plus a static ASCII "404"). After changing `field()`, run `node landing-page/scripts/prerender-ascii.mjs` to rewrite frame 0 in `index.html`, `404.html` and `listen.html`.
- **OS-aware download button**: the inline script in `<head>` sets `<html data-os="windows|mac|linux|other">` before first paint. It uses `navigator.userAgentData.platform`, falling back to the user agent. CSS (`.dl` block in `main.css`) shows "Download for Windows" or a disabled "Coming soon for macOS/Linux" button, so the label never flashes or shifts. The chevron menu (`[data-dl]`, logic in `main.js`) always offers the Windows build. Mobile, unknown and no-JS visitors get the Windows button. Force a state for testing with `?os=mac`, `?os=linux` or `?os=windows`. When a macOS/Linux build ships, swap its menu item's `<span aria-disabled>` for a link and remove that OS from the `[data-os=…] .dl-win` rules.
- **`/listen` share page**: the landing spot for "Listen on Bragi" (Discord Rich Presence, share links). It is served from `listen.html` through `cleanUrls`.
  - **URLs**: `/listen?v={videoId}` for a track. `?list=`, `?browse=` and `?channel=` also work for a playlist, album or artist.
  - **Validation**: `js/listen.js` reads only those four keys and uses the first one present. Video IDs (`?v=`) must match `/^[A-Za-z0-9_-]{11}$/` and collection IDs (`?list=`, `?browse=`, `?channel=`) must match `/^[A-Za-z0-9_-]{2,64}$/` (`OLAK5uy_` list IDs are labelled as Album); otherwise the page shows the "This link isn't valid" state.
  - **Clean links**: every other param (`si`, `feature`, `pp`, `utm_*`, …) is dropped, including from the address bar (`history.replaceState`). It is never forwarded.
  - **Share button**: matches the app's Share action. It shares the clean, tracker-free `/listen` link (falling back to `https://bragi.teamtom.club/listen` on non-HTTP origins): on touch devices through the native share sheet, otherwise by copying it to the clipboard, with a "Link copied" confirmation.
  - **Rendering**: nothing from the URL or from oEmbed is written as HTML. Only `textContent`, `href` and `src` are used.
  - **Track data**: the title and artist come from YouTube oEmbed with a 2.5 s timeout. If it fails, times out, or looks unsafe, the title falls back to "YouTube Music Track" and the thumbnail stays hidden (fail-closed).
  - **Artwork**: from `i.ytimg.com`, revealed only after oEmbed passes validation, with a rune placeholder when missing or blocked.
  - **CSP**: these two hosts are why the CSP allows `img-src https://i.ytimg.com` and `connect-src https://www.youtube.com`.
  - **Not indexed**: `X-Robots-Tag: noindex, nofollow, noarchive` (vercel.json) plus the matching robots meta tag. It is not in the sitemap. Never add `Disallow: /listen` to robots.txt, or crawlers can't see the noindex. Open Graph previews (Discord, WhatsApp, X) still work.
  - **Abuse model**: anyone can craft a `/listen` link, so the page is built so it can't be turned into a scam or redirect.
    - **No open redirect.** The page never redirects on its own. Every destination is fixed (`music.youtube.com`, GitHub), and only a validated ID is inserted. **Never add a `url=` / `next=` / `redirect=` parameter here.**
    - **Text is filtered.** The oEmbed title and artist are chosen by whoever uploaded the video. Text containing a link, domain, `@handle`, email, or a disguised domain like `site[.]com` or `site dot com` is not shown. The page falls back to "YouTube Music Track" and hides the thumbnail. Zero-width and bidi control characters are stripped. Titles are capped at 120 characters and artists at 80.
    - **Source is labelled.** The card says where the info comes from, where the button goes, and that Bragi isn't affiliated with YouTube or Google.
  - **Deep link**: `DEEP_LINK = true` is enabled in `js/listen.js`. "Listen on Bragi" tries `bragi://play?{key}={id}` first and falls back to the download page after 2.5 s only if the page remains focused and visible (cancelling on `blur`, `pagehide`, `visibilitychange` when `document.hidden`, or `!document.hasFocus()`).
- **Motion**: the hero entrance and the EQ bars are pure CSS. The app-shot zoom and the footer parallax use CSS scroll-driven animations (`animation-timeline`). Browsers without support show the static design. Reveal-on-scroll uses `[data-reveal]` and an IntersectionObserver. All motion is off under `prefers-reduced-motion`.
- **Images**: every `<img>` has `width`/`height`, `srcset` and `loading="lazy"`. New variants were made with ffmpeg, for example:
  `ffmpeg -i src.webp -vf "scale=800:-2:flags=lanczos" -c:v libwebp -quality 78 -compression_level 6 out-800.webp`
  (add `,format=yuva420p` to the filter for layers that need transparency).
- **Footer art**: `images/footer/fjord-{768,1280,1672}.webp` are encoded from the 1672×941 master artwork with [sharp](https://sharp.pixelplumbing.com/) at WebP quality 90 with `smartSubsample` (sharp YUV), so the saturated reds stay crisp. Avoid plain ffmpeg 4:2:0 at low quality for this image, because it smears the reds. For example:
  `sharp(src).resize({ width: 1280, kernel: 'lanczos3' }).webp({ quality: 90, smartSubsample: true, effort: 6, preset: 'photo' })`
- **Performance budget**: Lighthouse 12 scored 99–100 in every category on mobile and desktop. Keep new scripts `defer`red and new images lazy with explicit dimensions.
