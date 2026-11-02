// Browser platform shell only. Gameplay and every game UI remain in the shared Rust client.
const COPY = {
  'zh-CN': {
    preparing: '正在准备游戏…', downloading: '正在下载客户端和启动资源…',
    compiling: '正在编译客户端…', starting: '正在准备角色与界面…', failed: '游戏启动失败',
    client: '客户端', assets: '启动资源', files: '项', reload: '重新加载', full: '全屏', leave: '退出全屏',
    insecure: '请通过 HTTPS 或 localhost 打开游戏。',
    noGpu: '当前浏览器未提供 WebGPU。请使用已启用 WebGPU 的兼容浏览器。',
    noLocks: '当前浏览器不支持安全使用本地存档所需的 Web Locks。请使用兼容浏览器。',
    busy: '另一个标签页正在使用这个游戏存档。请先关闭那个游戏标签页，再重新加载。',
    downloaded: '已接收', warm: '后台准备界面资源', ready: '加载完成', start: '开始',
    readyToStart: '点击“开始”进入游戏并启用声音。', entering: '正在进入游戏…',
    errorDetail: '未能启动游戏，请检查连接后重新加载。',
    stopped: '游戏已退出', restart: '点击重新加载可再次进入游戏。',
  },
  'en-US': {
    preparing: 'Preparing the game…', downloading: 'Downloading the client and startup assets…',
    compiling: 'Compiling the client…', starting: 'Preparing the character and interface…', failed: 'Game could not start',
    client: 'Client', assets: 'Startup assets', files: 'files', reload: 'Reload', full: 'Full screen', leave: 'Exit full screen',
    insecure: 'Open the game over HTTPS or localhost.',
    noGpu: 'WebGPU is unavailable. Use a compatible browser with WebGPU enabled.',
    noLocks: 'This browser lacks Web Locks, which are required to protect the local game profile.',
    busy: 'Another tab is using this game profile. Close that game tab before reloading.',
    downloaded: 'Received', warm: 'Preparing interface resources in the background', ready: 'Loading complete', start: 'Start',
    readyToStart: 'Select Start to enter the game and enable sound.', entering: 'Entering the game…',
    errorDetail: 'The game could not start. Check the connection and reload.',
    stopped: 'Game closed', restart: 'Reload the page to play again.',
  },
};
const language = new URLSearchParams(location.search).get('locale') === 'en-US' ? 'en-US' : 'zh-CN';
const copy = COPY[language];
document.documentElement.lang = language;
import { installAudioBridge } from './audio-bridge.js';
import { installAssetWorkers } from './asset-bridge.js';
import { indexAssets, commonAssets, selectAssets, splitAssetWarmup, prefetchAssets, normalizeAsset, publishedHints, publishedBundles } from './asset-prefetch.js';
installAudioBridge();

const element = (id) => document.getElementById(id);
const canvas = element('myth-survivors');
const overlay = element('boot-overlay');
// Explicit local performance runs expose a readonly summary without a debugger.
// The normal game UI and every gameplay state remain in Rust.
if (new URLSearchParams(location.search).get('perf') === '1') {
  const readout = document.createElement('pre');
  readout.id = 'runtime-perf';
  readout.style.cssText = 'position:fixed;left:4px;bottom:4px;z-index:10;max-width:48vw;max-height:42vh;overflow:auto;pointer-events:none;background:#000d;color:#fff;font:10px monospace;white-space:pre-wrap';
  readout.textContent = 'Runtime measurement awaiting first frame';
  document.body.append(readout);
  window.__myth_survivors_perf = text => {
    const report = JSON.parse(text);
    window.__myth_runtime_perf = report;
    const {raw_frames, ...summary} = report;
    readout.textContent = JSON.stringify(summary, null, 2);
  };
}
let failed = false;
let ready = false;
let menuPrefetch = null;
let cancelBackground = null;
let startRequested = false;
const startButton = element('boot-start');
element('boot-stage').textContent = copy.preparing;
element('wasm-label').textContent = copy.client;
element('asset-label').textContent = copy.assets;
element('boot-reload').textContent = copy.reload;
element('boot-reload').addEventListener('click', () => location.reload());
startButton.textContent = copy.start;

function offerStart(start) {
  if (failed) return;
  element('boot-stage').textContent = copy.ready;
  element('boot-detail').textContent = copy.readyToStart;
  element('wasm-row').hidden = true;
  element('asset-row').hidden = true;
  startButton.hidden = false;
  startButton.disabled = false;
  startButton.focus({ preventScroll: true });
  startButton.addEventListener('click', () => {
    if (failed || startRequested) return;
    startRequested = true;
    startButton.disabled = true;
    startButton.hidden = true;
    element('boot-stage').textContent = copy.starting;
    element('boot-detail').textContent = copy.entering;
    // Menilla's capture-phase pointerdown/keydown hook resumes the exact output
    // context before this button activation. Start on this same user event;
    // do not defer output creation behind another resource or WASM await.
    try { start(); } catch (error) { failure(error); }
  }, {once: true});
}

function failure(error) {
  if (failed) return;
  cancelBackground?.();
  failed = true;
  overlay.hidden = false;
  startButton.hidden = true;
  startButton.disabled = true;
  element('boot-stage').textContent = copy.failed;
  element('boot-detail').textContent = copy.errorDetail;
  element('boot-error').hidden = false;
  element('boot-error').textContent = error?.message || String(error);
  element('boot-reload').hidden = false;
  element('wasm-row').hidden = true;
  element('asset-row').hidden = true;
  console.error(error);
}

// Rust signals ready only after its first real menu frame; returning from start_web
// alone does not mean a WebGPU surface or game UI has been presented.
window.__myth_survivors_boot = (stage, detail) => {
  if (failed) return;
  if (stage === 'error') { failure(new Error(detail || copy.errorDetail)); return; }
  if (stage === 'stopped') {
    cancelBackground?.();
    ready = false;
    overlay.hidden = false;
    startButton.hidden = true;
    startButton.disabled = true;
    element('boot-stage').textContent = copy.stopped;
    element('boot-detail').textContent = copy.restart;
    element('boot-reload').hidden = false;
    element('wasm-row').hidden = true;
    element('asset-row').hidden = true;
    element('web-controls').hidden = true;
    return;
  }
  if (stage === 'ready') {
    ready = true;
    overlay.hidden = true;
    element('web-controls').hidden = false;
    canvas.focus({ preventScroll: true });
    revealControls();
    menuPrefetch?.();
    return;
  }
  element('boot-stage').textContent = detail || copy.starting;
};
window.addEventListener('error', (event) => {
  if (event.error || event.message) failure(event.error || new Error(event.message));
});
window.addEventListener('unhandledrejection', (event) => failure(event.reason));
window.addEventListener('pagehide', () => cancelBackground?.());

let controlsTimer;
function revealControls() {
  if (!ready) return;
  const controls = element('web-controls');
  controls.classList.add('revealed');
  clearTimeout(controlsTimer);
  controlsTimer = setTimeout(() => controls.classList.remove('revealed'), 1800);
}
const fullButton = element('web-fullscreen');
fullButton.textContent = copy.full;
fullButton.hidden = !document.documentElement.requestFullscreen;
fullButton.addEventListener('click', async () => {
  try {
    if (document.fullscreenElement) await document.exitFullscreen();
    else await document.documentElement.requestFullscreen({ navigationUI: 'hide' });
  } catch (error) { console.warn('Fullscreen request:', error); }
  canvas.focus({ preventScroll: true });
});
document.addEventListener('fullscreenchange', () => {
  fullButton.textContent = document.fullscreenElement ? copy.leave : copy.full;
  fullButton.setAttribute('aria-pressed', String(Boolean(document.fullscreenElement)));
  if (ready) canvas.focus({ preventScroll: true });
});
canvas.addEventListener('pointermove', (event) => {
  if (event.clientX > innerWidth - 180 && event.clientY > innerHeight - 90) revealControls();
});
canvas.addEventListener('pointerdown', () => canvas.focus({ preventScroll: true }));
canvas.addEventListener('contextmenu', (event) => event.preventDefault());
canvas.addEventListener('keydown', (event) => {
  if (event.code === 'Tab') event.preventDefault();
});

async function holdProfileLock() {
  if (!navigator.locks?.request) throw new Error(copy.noLocks);
  let acquired;
  let refused;
  const admission = new Promise((resolve, reject) => { acquired = resolve; refused = reject; });
  // Do not await this request itself: its callback intentionally holds the lock
  // until the document unloads, including while the tab is merely unfocused.
  const holding = navigator.locks.request('myth-survivors.profile.v1', {
    mode: 'exclusive', ifAvailable: true,
  }, (lock) => {
    if (!lock) { refused(new Error(copy.busy)); return; }
    acquired();
    return new Promise((release) => window.addEventListener('unload', release, { once: true }));
  });
  holding.catch(refused);
  await admission;
}

const mib = (bytes) => `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
async function clientModule() {
  const response = await fetch(new URL('./myth_survivors_bg.wasm', import.meta.url));
  if (!response.ok) throw new Error(`Client HTTP ${response.status}`);
  const type = response.headers.get('content-type')?.split(';')[0].trim();
  if (type !== 'application/wasm') throw new Error(`Expected application/wasm, received ${type || '(missing MIME)'}`);
  const encoded = response.headers.get('content-encoding');
  // Fetch exposes decompressed bytes. A compressed Content-Length cannot be
  // used as their denominator; show a real byte count without a false percent.
  const total = !encoded || encoded === 'identity' ? Number(response.headers.get('content-length')) : 0;
  const progress = element('wasm-progress');
  let received = 0;
  const update = () => {
    if (failed) return;
    element('wasm-label').textContent = `${copy.client}: ${copy.downloaded} ${mib(received)}${total ? ` / ${mib(total)}` : ''}`;
    if (total > 0) { progress.max = total; progress.value = Math.min(received, total); }
  };
  let counted = response;
  if (response.body) {
    const reader = response.body.getReader();
    counted = new Response(new ReadableStream({
      async pull(controller) {
        try {
          const next = await reader.read();
          if (next.done) {
            controller.close();
            if (!failed) element('boot-detail').textContent = copy.compiling;
          } else {
            received += next.value.byteLength;
            update();
            controller.enqueue(next.value);
          }
        } catch (error) { controller.error(error); }
      },
      cancel(reason) { return reader.cancel(reason); },
    }), { status: response.status, headers: response.headers });
  }
  const module = WebAssembly.compileStreaming
    ? await WebAssembly.compileStreaming(counted)
    : await WebAssembly.compile(await counted.arrayBuffer());
  progress.max = 1;
  progress.value = 1;
  return module;
}

const packageCjkFonts = ['Fonts\\ARKai_T.TTF', 'Fonts\\ARKai_C.TTF', 'Fonts\\ARHei.TTF'];
const fallbackCjkFont = {
  name: 'fonts/MythSurvivorsSansSC-Regular.ttf', size: 7486820,
  sha256: 'add58b3f5d50b7e40129a37f1a9a88e4b5d5648c2001af4d7cc4f450fa1209dc',
};
function assetProgress({done, total, bytes}) {
  if (failed) return;
  const progress = element('asset-progress');
  progress.max = Math.max(1, total); progress.value = done;
  element('asset-label').textContent = `${copy.assets}: ${done} / ${total} ${copy.files} · ${mib(bytes)}`;
}
async function publishedReadSets(release) {
  // Older verified releases omit the optimization instead of issuing a 404.
  if (!release.files?.['asset-readsets.json']) return null;
  const response = await fetch(new URL('./asset-readsets.json', import.meta.url));
  if (!response.ok) throw new Error(`Asset read-set HTTP ${response.status}`);
  return response.json();
}
async function startupAssets(base, bundles) {
  const response = await fetch(new URL('__index', base));
  if (!response.ok) throw new Error(`Asset index HTTP ${response.status}`);
  const indexBytes = new Uint8Array(await response.arrayBuffer());
  if (indexBytes.length > 16 * 1024 * 1024) throw new Error('Asset index exceeds budget');
  const files = indexAssets(JSON.parse(new TextDecoder().decode(indexBytes)));
  const manifestResponse = await fetch(new URL('./boot-manifest.json', import.meta.url));
  let requested = [];
  if (manifestResponse.ok) {
    const manifest = await manifestResponse.json();
    requested = Array.isArray(manifest) ? manifest : manifest.files;
    if (!Array.isArray(requested) || !requested.every(name => typeof name === 'string')) throw new Error('Invalid boot manifest');
  } else if (manifestResponse.status !== 404) throw new Error(`Boot manifest HTTP ${manifestResponse.status}`);
  const candidates = [];
  const add = name => { const file = files.get(normalizeAsset(name)); if (file) candidates.push(file); };
  for (const name of packageCjkFonts) add(name);
  if (!packageCjkFonts.some(name => files.has(normalizeAsset(name)))) {
    candidates.push({...fallbackCjkFont, url: new URL(`./${fallbackCjkFont.name}`, import.meta.url).href});
  }
  for (const name of ['Fonts\\FRIZQT__.TTF', 'Wow.ini', ...requested]) add(name);
  // Stock model panes now use their source M2s instead of local geometry.
  // Seed these small UI dependencies before Window-thread FrameXML startup.
  for (const [key, file] of files) if (/^interface\\(cooldown|minimap)\\.*\.(m2|mdx|blp)$/.test(key)) candidates.push(file);
  candidates.push(...commonAssets(files, 'catalog'));
  for (const [key, file] of files) if (/^interface\\.*\.(xml|lua|toc)$/.test(key)) candidates.push(file);
  const selected = selectAssets(candidates);
  const progress = element('asset-progress');
  progress.max = Math.max(1, selected.length); progress.value = 0;
  const entries = [[new URL('__index', base).href, indexBytes]];
  let uiFont = null;
  const stats = await prefetchAssets(selected, {base, bundles,
    install: async (url, data, file) => {
      if (file.url) {
        const hash = Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', data)), b => b.toString(16).padStart(2, '0')).join('');
        if (hash !== file.sha256) throw new Error('Browser UI font integrity check failed');
        uiFont = data;
      } else if (/\.(mp3|ogg|wav)$/i.test(file.name)) {
        // Music uses the shared asynchronous audio reader, not Chain::read's
        // WASM cache. Retain this bounded startup request for that exact URL.
        window.__myth_audio_preload(url, data);
      } else entries.push([url, data]);
    },
    progress: assetProgress,
  });
  progress.value = progress.max;
  window.__myth_prefetch_stats = {startup: stats};
  return {entries, files, uiFont, selected};
}

function prepareMenuPrefetch(base, selected, bindings, bundles) {
  let started = false;
  return () => {
    if (started || !selected.length) return;
    started = true;
    const controller = new AbortController();
    cancelBackground = () => controller.abort();
    window.__myth_cancel_background_prefetch = cancelBackground;
    const status = document.createElement('div');
    status.id = 'asset-warmup';
    status.style.cssText = 'position:fixed;left:12px;bottom:8px;pointer-events:none;color:#aca797;background:#080d13cc;padding:4px 8px;font:12px system-ui;z-index:4';
    document.body.append(status);
    prefetchAssets(selected, {base, bundles, signal: controller.signal,
      install: (url, data) => bindings.install_asset_file(url, data),
      progress: ({done, total}) => { status.textContent = `${copy.warm}: ${done}/${total}`; },
    }).then(stats => { window.__myth_prefetch_stats.menu = stats; })
      .catch(error => {
        if (!controller.signal.aborted) console.warn('Optional menu prefetch:', error);
      }).finally(() => status.remove());
  };
}

async function boot() {
  if (!window.isSecureContext) throw new Error(copy.insecure);
  if (!navigator.gpu) throw new Error(copy.noGpu);
  await holdProfileLock();
  const descriptorResponse = await fetch(new URL('./release.json', document.baseURI), {cache: 'no-cache'});
  if (!descriptorResponse.ok) throw new Error(`Release descriptor HTTP ${descriptorResponse.status}`);
  const release = await descriptorResponse.json();
  if (release.schema_version !== 1 || !/^[a-f0-9]{64}$/.test(release.release)) throw new Error('Invalid release descriptor');
  const staticBase = new URL(release.static_base, document.baseURI);
  if (!import.meta.url.startsWith(staticBase.href)) throw new Error('Game version changed. Reload to use the current release.');
  const base = new URL(release.data_base.replace(/\/?$/, '/'), document.baseURI).href;
  if (new URL(base).origin !== location.origin || staticBase.origin !== location.origin) throw new Error('Release source must be same-origin');
  element('boot-stage').textContent = copy.downloading;
  const readSetsPromise = publishedReadSets(release);
  const [module, bindings, prepared, readSets] = await Promise.all([
    clientModule(), import('./myth_survivors.js'),
    readSetsPromise.then(readSets => startupAssets(base, publishedBundles(readSets, {data: base}))),
    readSetsPromise,
  ]);
  element('boot-stage').textContent = copy.starting;
  element('boot-detail').textContent = '';
  await bindings.default({ module_or_path: module });
  window.__myth_wasm_module = module;
  installAssetWorkers(module, undefined, readSets);
  // Seed the real format reader, not only the browser HTTP cache. Yield between
  // small installs so a large DBC does not combine with the next font/UI upload.
  let installedAt = performance.now();
  for (const [url, bytes] of prepared.entries) {
    bindings.install_asset_file(url, bytes);
    if (performance.now() - installedAt >= 4) {
      await new Promise(resolve => setTimeout(resolve, 0));
      installedAt = performance.now();
    }
  }
  prepared.entries.length = 0;
  if (prepared.uiFont) bindings.install_ui_font(prepared.uiFont);
  const startupReads = publishedHints(readSets, {data: base, kind: 'startup'})
    .map(name => prepared.files.get(normalizeAsset(name))).filter(Boolean);
  const warmup = splitAssetWarmup(startupReads, commonAssets(prepared.files, 'interface'), prepared.selected);
  if (warmup.beforeStart.length) {
    element('boot-stage').textContent = copy.assets;
    element('boot-detail').textContent = '';
    assetProgress({done: 0, total: warmup.beforeStart.length, bytes: 0});
    window.__myth_prefetch_stats.menu_startup = await prefetchAssets(warmup.beforeStart, {base,
      bundles: publishedBundles(readSets, {data: base}),
      install: (url, data) => bindings.install_asset_file(url, data), progress: assetProgress,
    });
    element('boot-stage').textContent = copy.starting;
    element('boot-detail').textContent = '';
  }
  menuPrefetch = prepareMenuPrefetch(base, warmup.afterStart, bindings, publishedBundles(readSets, {data: base}));
  offerStart(() => bindings.start_web(base));
}
boot().catch(failure);
