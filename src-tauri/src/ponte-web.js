// Catalogames — ponte do celular/tablet.
// Mesmo papel do ponte.js do PC (cria window.catalogame), mas fala com o app do PC pela rede.
// Tema, cor, idioma e número de colunas ficam guardados no próprio celular;
// jogos, listas, capas e gêneros são os do PC.
(() => {
  if (window.catalogame) return;
  const post = async (cmd, corpo, bruto, cab) => {
    const r = await fetch('/api/' + cmd, {
      method: 'POST', credentials: 'same-origin',
      headers: bruto ? { 'Content-Type': 'application/octet-stream', ...(cab || {}) } : { 'Content-Type': 'application/json' },
      body: bruto ? corpo : JSON.stringify(corpo || {}),
    });
    if (r.status === 401) { location.reload(); throw new Error('sem acesso'); }
    if (!r.ok) throw new Error((await r.text().catch(() => '')) || 'HTTP ' + r.status);
    return r;
  };
  const json = async (cmd, corpo) => (await post(cmd, corpo)).json();
  const bytes = async (cmd, corpo) => new Uint8Array(await (await post(cmd, corpo)).arrayBuffer());

  const LOCAIS = ['tema', 'cor', 'idioma', 'view', 'colunas'];
  let local = {};
  try { local = JSON.parse(localStorage.getItem('catalogames-celular') || '{}'); } catch {}
  let CONFIG = { ...(window.__CG_CONFIG__ || {}), ...local };
  let versao = null;

  window.catalogame = {
    info:           () => json('info'),
    load:           async () => { const r = await json('load'); return r.texto == null ? null : JSON.parse(r.texto); },
    save:           async s => { const r = await json('save', { json: s }); versao = r.v; return true; },
    writeCover:     async (name, b) => (await post('cover_write', b instanceof Uint8Array ? b : new Uint8Array(b), true, { 'x-nome': encodeURIComponent(name) })).text(),
    removeCover:    name => json('cover_remove', { name: String(name || '') }),
    coverURL:       async name => (await json('cover_url', { name: String(name || '') })).url,
    readCover:      async name => { try { const b = await bytes('cover_read', { name: String(name || '') }); return b.length ? b : null; } catch { return null; } },
    getConfig:      () => CONFIG,
    setConfig:      async c => {
      CONFIG = c && typeof c === 'object' ? c : {};
      const l = {}; LOCAIS.forEach(k => { if (k in CONFIG) l[k] = CONFIG[k]; });
      try { localStorage.setItem('catalogames-celular', JSON.stringify(l)); } catch {}
      return Array.isArray(CONFIG.generos) ? json('config_merge', { generos: CONFIG.generos }) : true;
    },
    fetchImage:     async url => {
      try {
        const b = await bytes('fetch_image', { url: String(url || '') });
        const i = b.indexOf(10); if (!b.length || i < 0) return null;
        return { type: new TextDecoder().decode(b.subarray(0, i)), bytes: b.slice(i + 1) };
      } catch { return null; }
    },
    sgdbSearch:     termo => json('sgdb_search', { termo: String(termo || '') }),
    sgdbGrids:      (id, page, st, tipo) => json('sgdb_grids', { gameId: String(id ?? ''), page: Number(page) || 0, estilo: String(st || ''), tipo: String(tipo || '') }),
    openExternal:   url => { if (/^https?:/i.test(url)) window.open(url, '_blank', 'noopener'); },
    // coisas que só existem no PC
    openDataFolder: () => {}, showInFolder: () => {}, importPick: async () => null, savePng: async () => null,
    updateCheck:    async () => ({ erro: 'celular' }), updateInstall: async () => ({ erro: 'celular' }), onUpdateProgress: () => {},
    // o PC (ou outro aparelho) mudou alguma coisa? confere de tempos em tempos
    aoMudarDados:   cb => {
      const ver = async () => {
        if (document.hidden) return;
        try { const r = await json('versao'); if (versao != null && r.v !== versao) cb(); versao = r.v; } catch {}
      };
      ver(); setInterval(ver, 4000);
      document.addEventListener('visibilitychange', ver);
    },
  };
})();
