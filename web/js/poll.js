// Polls and coalesced requests (12.4, 12.24). The page keeps at most one request in flight for each kind of poll.
// A poll never stacks: the next request starts only after the last one ends, and after the interval.

const MIN_MS = 100;
const MAX_MS = 60000;

const slots = new Map(); // kind -> { gen, timer, inflight }

function slot(kind) {
  if (!slots.has(kind)) slots.set(kind, { gen: 0, timer: null, inflight: null });
  return slots.get(kind);
}

// Start a poll of one kind. `fn` is an async function. It runs at once (unless `immediate` is false), then again `intervalMs`
// after each end. A second start of the same kind stops the first one; its request in flight ends first, so two requests of one
// kind never run together. A thrown error goes to `onError`; it never stops the poll. It gives {stop, now}.
export function startPoll(kind, fn, { intervalMs, immediate = true, onError = () => {} } = {}) {
  if (typeof kind !== "string" || kind === "") throw new Error("poll: the kind is a text.");
  if (!Number.isInteger(intervalMs) || intervalMs < MIN_MS || intervalMs > MAX_MS) {
    throw new Error(`poll: intervalMs is an integer from ${MIN_MS} to ${MAX_MS}.`);
  }
  const rec = slot(kind);
  rec.gen += 1;
  const gen = rec.gen;
  clearTimeout(rec.timer);
  rec.timer = null;

  async function tick() {
    rec.timer = null;
    // A request of the same kind is still in flight: wait for its end first.
    while (rec.inflight) await rec.inflight;
    if (rec.gen !== gen) return;
    const running = (async () => {
      try {
        await fn();
      } catch (error) {
        try {
          onError(error);
        } catch (ignored) {
          // A failing error handler never stops the poll.
        }
      }
    })();
    rec.inflight = running;
    await running;
    if (rec.inflight === running) rec.inflight = null;
    if (rec.gen === gen) rec.timer = setTimeout(tick, intervalMs);
  }

  if (immediate) tick();
  else rec.timer = setTimeout(tick, intervalMs);
  return {
    stop: () => stopPoll(kind, gen),
    // Ask for a request now, in place of the wait. It does nothing while a request is in flight.
    now: () => {
      if (rec.gen !== gen || rec.inflight) return;
      clearTimeout(rec.timer);
      tick();
    },
  };
}

// Stop the poll of a kind. The request in flight ends. `gen` limits the stop to one start (for the handle).
export function stopPoll(kind, gen) {
  const rec = slots.get(kind);
  if (!rec || (gen !== undefined && rec.gen !== gen)) return;
  rec.gen += 1;
  clearTimeout(rec.timer);
  rec.timer = null;
}

// True while a request of this kind is in flight.
export function inFlight(kind) {
  const rec = slots.get(kind);
  return !!rec && rec.inflight !== null;
}

// A function that never runs two calls together. A call while one runs waits; of the calls that wait, only the newest runs, with
// its arguments, when the running call ends (12.4: "sends the newest state when the answer comes"). Each waiting call gets the result
// of the call that ran for it. A call that ends with an error gives the error to the callers of that call.
export function coalesce(fn) {
  let running = false;
  let waiting = null; // { args, promise, resolve, reject }

  function start(args) {
    running = true;
    const result = Promise.resolve().then(() => fn(...args));
    result.then(
      () => next(),
      () => next(),
    );
    return result;
  }

  function next() {
    running = false;
    if (!waiting) return;
    const job = waiting;
    waiting = null;
    start(job.args).then(job.resolve, job.reject);
  }

  return (...args) => {
    if (!running) return start(args);
    if (!waiting) {
      waiting = { args };
      waiting.promise = new Promise((resolve, reject) => {
        waiting.resolve = resolve;
        waiting.reject = reject;
      });
    } else {
      waiting.args = args;
    }
    return waiting.promise;
  };
}
