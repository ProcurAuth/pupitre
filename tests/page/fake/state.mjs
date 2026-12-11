// SPDX-License-Identifier: MIT OR Apache-2.0
// The state of the fake API. It lives in memory and starts again from the seed at each variant request.
// It holds the model of the volume (files and their text), the runs, the stored keys and the clock.
import { createRequire } from 'node:module';
import { makeRuns, loadSeedRuns } from './runs.mjs';
import { demoKey, demoBlob } from './sshkey.mjs';

const require = createRequire(import.meta.url);
const createModel = require('./model.cjs');

/**
 * Build the state.
 *
 * @param {object} o
 * @param {object} o.seed     The seed (tests/page/seed/*.json).
 * @param {object} o.config   The config of the fake (DEFAULT_CONFIG with the changes of the caller).
 * @param {object} o.variant  `{scale, key, read_only}`: the variant of the page (`key` is `none`, `saved`, `pass` or `wrongpass`; `read_only` is the member of the session, 5.8).
 * @param {() => number} [o.clock] The clock in milliseconds. Default: the real clock, moved so that the time of the seed is now.
 * @param {object} [o.hooks]  The hooks of the extensions (`sealKeyId`, `outcome`).
 */
export function buildState({ seed, config, variant, clock, hooks }) {
  const offset = Date.parse(seed.now) - Date.now();
  const now = clock || (() => Date.now() + offset);
  const st = {
    seed, config, variant, hooks: hooks || {}, D: createModel(seed), revision: 17, runs: new Map(), keys: new Map(),
    now, iso: () => new Date(now()).toISOString(),
  };
  st.runs_ = makeRuns(st);
  loadSeedRuns(st);
  // The keys of the server store. The keys of the browser store belong to the page (11.6).
  if (variant.key !== 'none') {
    (seed.keys || []).filter(k => k.store === 'server').forEach((k, i) => {
      const pub = demoKey(21 + i);
      const created = new Date(Date.parse(seed.now) - (i + 1) * 86400000);
      st.keys.set(k.name, {
        name: k.name, type: k.type, fingerprint: pub.fingerprint, public_key: pub.text, created_at: created.toISOString(),
        blob: demoBlob(k.name, pub.fingerprint, Math.floor(created.getTime() / 1000)),
      });
    });
  }
  /** The state as plain data, for the checks (`GET /__fake/state`). */
  st.snapshot = () => ({
    revision: st.revision, now: st.iso(), variant,
    files: Object.fromEntries(Object.entries(st.D.files)),
    runs: [...st.runs.values()].map(r => st.runs_.summary(r)),
    keys: [...st.keys.values()].map(k => ({ name: k.name, type: k.type, fingerprint: k.fingerprint })),
  });
  st.stop = () => {};
  return st;
}
