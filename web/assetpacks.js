// Serves the game's asset requests out of a few hundred bundles instead of
// tens of thousands of files (GitHub Pages rate-limits bursts of requests;
// itch.io allows 1,000 files). Injected by tools/pack/pack.py; unbundled
// local builds don't use it.
//
// Bevy fetches `assets/<path>`. We work out which bundle holds the path,
// download that bundle once, and answer from it. Bundles are stored in Cache
// Storage by content hash, so a returning player only downloads changes.
(function (INDEX) {
  // INDEX = { packs: { name: contentHash }, where: { path: packName } }
  var base = new URL('./assets/', document.baseURI).href;
  var network = window.fetch.bind(window);
  var stats = window.starconPacks = { downloads: 0, cached: 0, retries: 0, hits: 0, misses: [] };
  var open = {}; // name -> { ready: Promise<Map>, used: ms, stored: bool }
  var store = Promise.resolve().then(function () { return caches.open('starcon-packs:' + base); })
    .catch(function () { return null; }); // private window etc.
  var sleep = function (ms) { return new Promise(function (r) { setTimeout(r, ms); }); };

  // Must match pack_of() in tools/pack/pack.py.
  function packOf(path) {
    if (INDEX.where[path]) return INDEX.where[path];
    var p = path.split('/');
    if (p[0] === 'ships' && p.length > 2) return 'ships-' + p[1];
    if (p[0] === 'ships_hd' && p.length > 3) return 'hd-' + p[1] + '-' + p[2];
    if (p[0] === 'ships_hd' && p.length > 2) return 'hd-' + p[1];
    if (p[0] === 'ultimate') return 'combos-' + p[1].slice(0, 5);
    if (p[0] === 'heist') return 'heist';
    return 'core';
  }

  // Bundle = u32 header length, JSON [[path, length, type], ...], bytes.
  function unpack(buf) {
    var start = 4 + new DataView(buf).getUint32(0, true);
    var rows = JSON.parse(new TextDecoder().decode(new Uint8Array(buf, 4, start - 4)));
    var files = new Map(), at = start;
    rows.forEach(function (r) {
      files.set(r[0], [new Uint8Array(buf, at, r[1]), r[2]]);
      at += r[1];
    });
    if (at !== buf.byteLength) throw new Error('truncated bundle');
    return files;
  }

  // Wait out rate limits and dropped connections (about five minutes in
  // all) instead of failing: a sprite that arrives late beats a missing one.
  async function download(url) {
    for (var i = 0; ; i++) {
      var wait = Math.min(30, Math.pow(2, i)), problem;
      try {
        var res = await network(url);
        if (res.ok) {
          var buf = await res.arrayBuffer();
          return [buf, unpack(buf)];
        }
        problem = 'HTTP ' + res.status;
        if (res.status === 404 || res.status === 403) i = 99;
        wait = Math.min(120, Math.max(wait, Number(res.headers.get('retry-after')) || 0));
      } catch (e) { problem = e; }
      if (i >= 13) throw new Error(url + ': ' + problem);
      stats.retries++;
      console.warn('asset bundle', url, String(problem), 'retrying in', wait, 's');
      await sleep(wait * (0.8 + 0.4 * Math.random()) * 1000);
    }
  }

  async function load(name, entry) {
    var url = new URL('./packs/' + name + '.bin?v=' + INDEX.packs[name], document.baseURI).href;
    var cache = await store;
    try {
      var hit = cache && await cache.match(url);
      if (hit) {
        var kept = unpack(await hit.arrayBuffer());
        stats.cached++;
        entry.stored = true;
        return kept;
      }
    } catch (e) { /* damaged copy: download it again */ }
    stats.downloads++;
    var got = await download(url);
    if (cache) cache.put(url, new Response(got[0])).then(function () { entry.stored = true; }, function () {});
    return got[1];
  }

  function get(name) {
    if (!INDEX.packs[name]) return Promise.resolve(null);
    var entry = open[name];
    if (!entry) {
      entry = open[name] = { stored: false };
      entry.ready = load(name, entry);
      entry.ready.catch(function () { delete open[name]; });
    }
    entry.used = Date.now();
    return entry.ready;
  }

  // Free bundles nobody has read for a minute, if they are safely on disk.
  setInterval(function () {
    Object.keys(open).forEach(function (n) {
      if (open[n].stored && Date.now() - open[n].used > 60000) delete open[n];
    });
  }, 20000);

  // Drop bundles from older builds.
  store.then(async function (cache) {
    if (!cache) return;
    var keep = new Set(Object.keys(INDEX.packs).map(function (n) {
      return new URL('./packs/' + n + '.bin?v=' + INDEX.packs[n], document.baseURI).href;
    }));
    (await cache.keys()).forEach(function (r) { if (!keep.has(r.url)) cache.delete(r); });
  }).catch(function () {});

  window.fetch = async function (input, options) {
    var href = new URL(input instanceof Request ? input.url : input, document.baseURI).href;
    if (!href.startsWith(base)) return network(input, options);
    var path = decodeURIComponent(href.slice(base.length).split(/[?#]/)[0]);
    if (path.startsWith('music/')) return network(input, options); // plain files
    try {
      var files = await get(packOf(path));
      var file = files && files.get(path);
      if (file) {
        stats.hits++;
        return new Response(file[0], { headers: { 'Content-Type': file[1] } });
      }
    } catch (e) {
      console.error('asset bundle failed', e);
      return new Response(null, { status: 503 });
    }
    if (stats.misses.length < 200) stats.misses.push(path);
    return new Response(null, { status: 404 });
  };
})(__PACK_INDEX__);
