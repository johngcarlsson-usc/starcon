// Injected only into the preview. Retain compressed bytes, decode through
// Bevy's normal image/audio loaders. Scope the adapter to this site's assets.
async function prepareAssets(packs) {
  const base = new URL('./assets/', document.baseURI).href;
  const network = window.fetch.bind(window);
  const files = new Map();
  const stats = window.starconAssetStats = { downloads: 0, cached: 0, hits: 0, misses: [] };
  const label = document.querySelector('#loading small');
  let cache;
  try { cache = await caches.open('starcon-packs-v1:' + base); } catch {}
  async function valid(response, name, size) {
    if (!response?.ok) return null;
    const bytes = await response.arrayBuffer();
    if (bytes.byteLength !== size) return null;
    if (window.crypto?.subtle) {
      const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
      if (Array.from(hash, x => x.toString(16).padStart(2, '0')).join('') + '.bin' !== name)
        return null;
    }
    return bytes;
  }
  async function load([name, size]) {
    let bytes;
    try { bytes = await valid(await cache?.match(name), name, size); } catch {}
    if (bytes) {
      stats.cached++;
    } else {
      stats.downloads++;
      bytes = await valid(await network(name), name, size);
      if (!bytes) throw new Error('Incomplete asset pack ' + name);
      try { await cache?.put(name, new Response(bytes)); } catch {}
    }
    const start = 4 + new DataView(bytes).getUint32(0, true);
    const rows = JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 4, start-4)));
    let offset = start;
    for (const [path, length, type] of rows) {
      files.set(new URL(path, base).href, [new Uint8Array(bytes, offset, length), type]);
      offset += length;
    }
    if (offset !== size) throw new Error('Bad asset index');
    if (label) label.textContent = 'Loaded ' + (stats.cached + stats.downloads) + ' of ' + packs.length + ' packs';
  }
  // Bound simultaneous network, digest and cache buffers on mobile.
  for (let i = 0; i < packs.length; i += 2)
    await Promise.all(packs.slice(i, i+2).map(load));
  const keep = new Set(packs.map(([name]) => new URL(name, document.baseURI).href));
  if (cache) {
    try {
      for (const entry of await cache.keys())
        if (!keep.has(entry.url)) await cache.delete(entry);
    } catch {}
  }
  window.fetch = async (input, options) => {
    const url = new URL(input instanceof Request ? input.url : input, document.baseURI);
    if (url.href.startsWith(base) && (options?.method ?? input.method ?? 'GET') === 'GET') {
      url.search = url.hash = '';
      const item = files.get(url.href);
      if (item) {
        stats.hits++;
        return new Response(item[0], {headers: {'Content-Type': item[1]}});
      }
      const path = url.href.slice(base.length);
      if (!['music/title.mp3', 'music/melee.mp3','ui/icon-180.png','ui/icon-192.png'].includes(path)) {
        if (stats.misses.length < 100) stats.misses.push(path);
        return new Response(null, {status: 404});
      }
    }
    return network(input, options);
  };
}
