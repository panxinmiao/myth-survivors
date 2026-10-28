// Dedicated CPU WASM instance: source parsing never runs on the Window thread.
import init, { asset_worker_prepare, asset_worker_next } from './myth_survivors.js';
import {AssetTransferWindow} from './asset-bridge.js';
let ready = false;
let failed = false;
let flow;
globalThis.__myth_asset_progress = detail => postMessage({kind: 'progress', detail});
globalThis.__myth_asset_stage = (stage, milliseconds) => postMessage({kind: 'stage_metric', stage, milliseconds});
self.onmessage = async ({data}) => {
  if (failed) return;
  try {
    if (data.kind === 'start' && !ready) {
      await init({module_or_path: data.module});
      const started = performance.now();
      asset_worker_prepare(data.request);
      postMessage({kind: 'decoded', milliseconds: performance.now() - started});
      ready = true;
      flow = new AssetTransferWindow(asset_worker_next, payload => {
        if (payload.buffer) postMessage(payload, [payload.buffer]); else postMessage(payload);
      });
      flow.pump();
    } else if (data.kind === 'ack' && ready) flow.acknowledge(data.sequence);
  } catch (error) {
    failed = true;
    postMessage({kind: 'error', detail: `Asset worker: ${error?.stack || error}`});
  }
};
