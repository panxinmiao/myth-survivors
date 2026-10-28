// A small credit window bounds Worker output without making each tiny texture
// wait an entire display frame. A large single object occupies the window alone.
export class AssetTransferWindow {
  constructor(read, send, maxItems = 8, maxBytes = 8 * 1024 * 1024) {
    this.read = read; this.send = send; this.maxItems = maxItems; this.maxBytes = maxBytes;
    this.outstanding = new Map(); this.bytes = 0; this.serial = 0;
    this.pending = null; this.exhausted = false; this.completed = false;
  }
  pump() {
    while (!this.exhausted && this.outstanding.size < this.maxItems && this.bytes < this.maxBytes) {
      const item = this.pending ?? this.read();
      this.pending = null;
      if (item === null) { this.exhausted = true; break; }
      const bytes = item.buffer.byteLength;
      if (this.outstanding.size && this.bytes + bytes > this.maxBytes) { this.pending = item; break; }
      item.sequence = ++this.serial;
      this.outstanding.set(item.sequence, bytes); this.bytes += bytes;
      this.send(item);
    }
    if (this.exhausted && !this.outstanding.size && !this.completed) {
      this.completed = true; this.send({kind: 'done'});
    }
  }
  acknowledge(sequence) {
    if (!this.outstanding.has(sequence)) return;
    this.bytes -= this.outstanding.get(sequence); this.outstanding.delete(sequence); this.pump();
  }
}

// Shared by map and wardrobe jobs; never stores game state or advances rules.
export function installAssetWorkers(module) {
  if (!(module instanceof WebAssembly.Module)) throw new Error('Asset workers require a compiled WASM module');
  globalThis.__myth_asset_start = (request, receive) => {
    const summary = {kind: JSON.parse(request).kind, started: performance.now(), status: 'decoding', decodeMs: 0, bytes: 0, payloads: 0, receiveMs: 0, maxReceiveMs: 0, byKind: {}, stages: {}};
    const records = globalThis.__myth_asset_stats ??= [];
    records.push(summary);
    if (records.length > 12) records.splice(0, records.length - 12);
    const worker = new Worker(new URL('./asset-worker.js', import.meta.url), {type: 'module', name: 'Myth asset decoder'});
    let stopped = false;
    const waiting = new Set();
    const stop = () => { if (!stopped) { stopped = true; worker.terminate(); summary.elapsedMs = performance.now() - summary.started; if (summary.status !== 'done' && summary.status !== 'error') summary.status = 'cancelled'; } };
    worker.onmessage = ({data}) => {
      if (stopped) return;
      if (data.kind === 'decoded') { summary.decodeMs = data.milliseconds; summary.status = 'transferring'; return; }
      if (data.kind === 'stage_metric') { summary.stages[data.stage] = data.milliseconds; return; }
      if (data.buffer) {
        summary.bytes += data.buffer.byteLength; summary.payloads++;
        const group = summary.byKind[data.kind] ??= {count: 0, bytes: 0, receiveMs: 0, maxReceiveMs: 0, maxKey: ''};
        group.count++; group.bytes += data.buffer.byteLength;
      }
      if (data.kind === 'done' || data.kind === 'error') summary.status = data.kind;
      if (Number.isInteger(data.sequence)) waiting.add(data.sequence);
      receive(data);
      if (data.kind === 'done' || data.kind === 'error') stop();
    };
    worker.onerror = event => {
      if (stopped) return;
      summary.status = 'error'; event.preventDefault();
      receive({kind: 'error', detail: event.message || 'Asset worker terminated'}); stop();
    };
    worker.onmessageerror = () => {
      if (stopped) return;
      summary.status = 'error'; receive({kind: 'error', detail: 'Asset worker payload could not be transferred'}); stop();
    };
    worker.postMessage({kind: 'start', module, request});
    return {
      advance(sequence) { if (!stopped && waiting.delete(sequence)) worker.postMessage({kind: 'ack', sequence}); },
      recordReceive(kind, key, milliseconds) {
        const group = summary.byKind[kind] ??= {count: 0, bytes: 0, receiveMs: 0, maxReceiveMs: 0, maxKey: ''};
        group.receiveMs += milliseconds;
        if (milliseconds > group.maxReceiveMs) { group.maxReceiveMs = milliseconds; group.maxKey = key; }
        summary.receiveMs += milliseconds;
        if (milliseconds > summary.maxReceiveMs) { summary.maxReceiveMs = milliseconds; summary.maxReceiveKind = kind; summary.maxReceiveKey = key; }
      },
      cancel: stop,
    };
  };
}
