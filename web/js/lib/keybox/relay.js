// SPDX-License-Identifier: MIT OR Apache-2.0
// The relay loop of the page (11.8). It polls the signer route (5.22), gives each sign request to the key worker, and sends the
// replies back at the next poll. It holds no key: `sign` is a function that the caller gives.
//
//   const relay = createRelay({ runId, channel, post, sign, after, onEvent })
//   relay.start()           begin the loop (a second call does nothing)
//   relay.stop(reason)      end the loop at once and abort the poll in flight
//   relay.status()          {running, state, lastOkAt, after, reason}
//
// `post(body, signal)` sends {channel, after, replies} to the signer route and gives its answer. A thrown error has a `code`:
// `wrong_channel` and `run_finished` stop the loop (5.22). Another error is a network error: the loop waits 2 s and polls again.
// `sign({n, host, data})` gives {signature} (base64) or {refused} (a code of 11.9). A throw stops the loop with the reason `key_failed`.
// `onEvent(event)` gets {type: "state", state}, {type: "reply", n, refused?}, {type: "stopped", reason}.
//
// The loop makes one poll at a time. It signs the requests of one answer in the order of `n`. It answers `replay` for an `n` that
// is not above the last `n` and it never gives such a request to the worker. It reads at most `MAX_REQUESTS` requests of one
// answer: the next poll brings the others.

export const RETRY_MS = 2000;
/** The most requests that the loop reads from one answer. It is 2 x the top of the range of `runner.forks` (6.12). */
export const MAX_REQUESTS = 200;
/** The relay is `detached` after 40 s without a successful poll (4.24). */
export const DETACH_MS = 40000;
/** The shortest time between two polls that gave no request. A server that answers at once cannot make a tight loop. */
export const MIN_EMPTY_POLL_MS = 200;
/** The most base64 characters of the data of one request (the data has 8192 bytes at most, 11.9). */
export const MAX_DATA_B64 = Math.ceil(8192 / 3) * 4;

const STATES = new Set(["attached", "done"]);

/** True for a sign request that has the members of 5.22 in the right types. */
function wellFormed(r) {
  return !!r && typeof r === "object" && Number.isSafeInteger(r.n) && r.n > 0 && typeof r.host === "string" && typeof r.data === "string";
}

export function createRelay({
  runId, channel, post, sign, after = 0, onEvent = () => {}, now = () => Date.now(),
  sleep = (ms, signal) => new Promise((resolve) => {
    const t = setTimeout(resolve, ms);
    if (signal) signal.addEventListener("abort", () => { clearTimeout(t); resolve(); }, { once: true });
  }),
}) {
  let running = false;
  let state = "attached";
  let reason = null;
  let lastOkAt = now();
  let last = after;
  let pending = [];
  let ctrl = null;
  let loop = null;

  function emit(event) {
    try {
      onEvent(event);
    } catch {
      // A listener that throws never stops the loop.
    }
  }

  function setState(next) {
    if (state === next) return;
    state = next;
    emit({ type: "state", state });
  }

  function finish(why, finalState) {
    if (!running) return;
    running = false;
    reason = why;
    if (ctrl) ctrl.abort();
    setState(finalState);
    emit({ type: "stopped", reason: why });
  }

  async function answerOne(request) {
    // `n` must rise: the replay check of the loop comes before the worker (the worker has its own).
    if (request.n <= last) return { n: request.n, refused: "replay" };
    last = request.n;
    if (request.data.length > MAX_DATA_B64) return { n: request.n, refused: "not_userauth" };
    const result = await sign({ n: request.n, host: request.host, data: request.data });
    if (result && typeof result.signature === "string") return { n: request.n, signature: result.signature };
    return { n: request.n, refused: result && typeof result.refused === "string" ? result.refused : "not_userauth" };
  }

  async function body() {
    while (running) {
      const replies = pending;
      pending = [];
      let answer;
      ctrl = new AbortController();
      try {
        answer = await post({ channel, after: last, replies }, ctrl.signal);
      } catch (error) {
        if (!running) return;
        const code = error && error.code;
        if (code === "wrong_channel" || code === "run_finished") {
          finish(code, "stopped");
          return;
        }
        pending = replies.concat(pending); // the replies go with the next poll
        if (now() - lastOkAt > DETACH_MS) setState("detached");
        await sleep(RETRY_MS, ctrl.signal);
        continue;
      }
      if (!running) return;
      if (!answer || typeof answer !== "object" || !STATES.has(answer.state) || !Array.isArray(answer.requests)) {
        pending = replies.concat(pending);
        await sleep(RETRY_MS, ctrl.signal);
        continue;
      }
      lastOkAt = now();
      setState("attached");
      if (answer.state === "done") {
        finish("done", "done");
        return;
      }
      const requests = answer.requests.filter(wellFormed).sort((a, b) => a.n - b.n).slice(0, MAX_REQUESTS);
      for (const request of requests) {
        let reply;
        try {
          reply = await answerOne(request);
        } catch {
          finish("key_failed", "stopped");
          return;
        }
        if (!running) return;
        pending.push(reply);
        emit({ type: "reply", n: reply.n, refused: reply.refused });
      }
      if (!requests.length && replies.length === 0) await sleep(MIN_EMPTY_POLL_MS, ctrl.signal);
    }
  }

  return {
    start() {
      if (running || loop) return;
      running = true;
      lastOkAt = now();
      loop = body().catch(() => finish("failed", "stopped"));
    },
    stop(why = "stopped") {
      finish(why, "stopped");
    },
    status() {
      const late = running && now() - lastOkAt > DETACH_MS;
      return { running, state: late ? "detached" : state, lastOkAt, after: last, reason };
    },
    /** A promise that settles when the loop ends. For the tests. */
    get ended() {
      return loop;
    },
  };
}
