# Starcon browser preview

This branch leaves the Pages workflow and default Cargo features alone.
The preview workflow uploads an Actions artifact.
It has no publish step. Use the same build on both computers.

Download **starcon-preview** from the Actions run, unzip, and run the
following command inside the directory containing index.html.

    python3 -m http.server 8080 --bind 127.0.0.1

Open http://127.0.0.1:8080/ in a browser. Use the same existing
`?signal=wss://…` parameter for online games if needed. Opening the HTML
directly from disk will not work. Cache Storage needs localhost or HTTPS.

## What to compare

1. Open browser developer tools, select Network, leave caching enabled,
   and note initial load time and transferred bytes. Let the menu settle.
2. Clear the network log and play three fleet melees. Include both forms
   of the Guardian and X-Form, the Orz turret and a few hyper combos.
   Look for missing art and inspect the network log for requests to
   `/assets/ships/` or `/assets/atlases/`. The target is zero.
3. Inspect `window.starconAssetStats` in the console. The hits field counts
   logical local asset reads, not HTTP requests. Check misses for unresolved
   paths. The two long music tracks and app icons are separate files.
4. Reload. On a browser with persistent storage available, cached should
   equal the pack count and downloads should be zero. The page, JS, WASM
   and music can still require network access.

The preview uses 26 padded sheets with 64 views apiece. It retains one
north-facing PNG per class for exact collision geometry. Weapons, effects,
alternate forms and short audio stay in their original formats inside
content-addressed packs. The browser retains the raw packs for the session
in addition to decoded Bevy assets. Cache storage is optional. Clearing
site data drops persistent copies. A bad cached digest causes a refetch.

## Tests

With Python, Pillow and Playwright installed, run from the repository root.

    python3 -m playwright install chromium
    python3 tools/preview/test_browser.py
    python3 tools/preview/smoke.py

The last test needs the extracted preview in dist/. It checks WASM startup
and reads all 26 sheets three times offline. This is a synthetic asset test,
not a substitute for a two-player match. The build checks every atlas cell
against its source PNG after encoding. See the preview workflow for the Rust
target, wasm-bindgen version and packaging commands.
