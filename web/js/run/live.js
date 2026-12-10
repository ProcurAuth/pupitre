// The run that the Run tab shows (12.10): a live run of the pair, or the run that ended in this page. A LiveRun reads the run record
// (5.19), the events and the output (5.20) each second while the run is live, and one more time after its end. It also stops the run (5.23).
//
//   const run = new LiveRun(id)
//   run.on(fn)            fn() after each change of the record, the output or the host states
//   run.start()           begin the polls
//   run.stop()            POST /api/runs/{r}/cancel
//   run.destroy()         end the polls

import { ApiError, api } from "../api.js";
import { reportError } from "../errors.js";
import { startPoll, stopPoll } from "../poll.js";

export const POLL_MS = 1000;
const LIVE = new Set(["starting", "running"]);

export const isLive = (status) => LIVE.has(status);

export class LiveRun {
  constructor(id, { startedHere = false } = {}) {
    this.id = id;
    this.startedHere = startedHere;
    this.record = null;
    this.text = "";
    this.length = 0;
    this.lastSeq = 0;
    this.complete = false;
    this.outputTruncated = false;
    this.eventsTruncated = false;
    this.decoder = new TextDecoder("utf-8");
    this.listeners = new Set();
    this.kind = `run:${id}`;
    this.dead = false;
    this.handle = null;
  }

  on(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  emit() {
    for (const fn of [...this.listeners]) fn();
  }

  get live() {
    return !!this.record && isLive(this.record.status);
  }

  // The state of each host from the record (5.19): {host: state}.
  hostStates() {
    const out = {};
    if (!this.record) return out;
    for (const item of this.record.counts || []) out[item.host] = item.state;
    return out;
  }

  // One round of the polls: the record, then the events and the output. A failed round is tried again at the next tick.
  async tick() {
    if (this.dead) return;
    const record = await api.get(`api/runs/${this.id}`);
    if (this.dead) return;
    const events = await api.get(`api/runs/${this.id}/events`, { after: this.lastSeq });
    this.lastSeq = events.last_seq;
    this.eventsTruncated = events.truncated === true || record.events_truncated === true;
    let more = true;
    // The output comes in blocks of at most 1 MiB: read until the page has the whole output of the moment.
    while (more && !this.dead) {
      const answer = await api.get(`api/runs/${this.id}/output`, { offset: this.length }, undefined, { raw: true });
      const length = Number(answer.headers.get("X-Pupitre-Output-Length"));
      if (answer.bytes.length) {
        this.text += this.decoder.decode(answer.bytes, { stream: true });
        this.length += answer.bytes.length;
      }
      this.outputTruncated = answer.headers.get("X-Pupitre-Output-Truncated") === "true" || record.output_truncated === true;
      more = answer.bytes.length > 0 && this.length < length;
    }
    if (this.dead) return;
    this.record = record;
    // A final run: read the record and the end of the output one more time, then stop (the record is the last word).
    if (!isLive(record.status)) {
      this.complete = true;
      this.end();
    }
    this.emit();
  }

  start() {
    if (this.handle || this.dead) return;
    this.handle = startPoll(this.kind, () => this.tick(), {
      intervalMs: POLL_MS,
      onError: (error) => {
        if (error instanceof ApiError && error.code === "not_found") this.end();
      },
    });
  }

  // Read the run one more time now (after a stop or a `run_finished`).
  async reload() {
    try {
      await this.tick();
    } catch (error) {
      if (error instanceof ApiError) reportError(error);
      else throw error;
    }
  }

  end() {
    if (this.handle) {
      this.handle.stop();
      this.handle = null;
    }
    stopPoll(this.kind);
  }

  // Stop the run at once, with no question (4.29, 5.23).
  async stop() {
    try {
      this.record = { ...(await api.post(`api/runs/${this.id}/cancel`)), counts: undefined, ...{} };
    } catch (error) {
      if (!(error instanceof ApiError)) throw error;
      const plan = reportError(error);
      if (!plan.reload && error.code !== "run_finished") return;
    }
    await this.reload();
  }

  destroy() {
    this.dead = true;
    this.end();
    this.listeners.clear();
  }
}

// The live run of a pair that another page started, or the newest live run of the pair (12.10). It gives the run id or null.
export async function findLiveRun(inventory, playbook) {
  const list = await api.get("api/runs", { inventory, playbook, limit: 10 });
  const live = list.items.find((item) => isLive(item.status));
  return live ? live.id : null;
}
