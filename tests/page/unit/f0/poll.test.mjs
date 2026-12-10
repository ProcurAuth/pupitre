// Tests of web/js/poll.js (12.4, 12.24): one request in flight for each kind, and a poll never stacks.
import test, { mock } from "node:test";
import assert from "node:assert/strict";

const P = await import("../../../../web/js/poll.js");

const flush = () => new Promise((resolve) => setImmediate(resolve));
const deferred = () => {
  let resolve;
  let reject;
  const promise = new Promise((a, b) => {
    resolve = a;
    reject = b;
  });
  return { promise, resolve, reject };
};

function tracker() {
  const t = { starts: 0, running: 0, max: 0, pending: [] };
  t.fn = () => {
    t.starts += 1;
    t.running += 1;
    t.max = Math.max(t.max, t.running);
    const d = deferred();
    t.pending.push(d);
    return d.promise.finally(() => {
      t.running -= 1;
    });
  };
  t.finish = async () => {
    t.pending.shift().resolve();
    await flush();
  };
  return t;
}

test("p12_24_a_poll_never_stacks_while_a_request_is_in_flight", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const t = tracker();
    const h = P.startPoll("a", t.fn, { intervalMs: 1000 });
    await flush();
    assert.equal(t.starts, 1);
    assert.equal(P.inFlight("a"), true);
    mock.timers.tick(10000); // the request is slow: no second request
    await flush();
    assert.equal(t.starts, 1);
    await t.finish();
    assert.equal(P.inFlight("a"), false);
    mock.timers.tick(999);
    await flush();
    assert.equal(t.starts, 1);
    mock.timers.tick(1);
    await flush();
    assert.equal(t.starts, 2);
    assert.equal(t.max, 1);
    h.stop();
    await t.finish();
    mock.timers.tick(5000);
    await flush();
    assert.equal(t.starts, 2);
  } finally {
    mock.timers.reset();
  }
});

test("p12_24_the_next_request_waits_for_the_interval_after_the_end_of_the_last_one", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const t = tracker();
    const h = P.startPoll("b", t.fn, { intervalMs: 500 });
    await flush();
    mock.timers.tick(400); // time in flight does not count
    await t.finish();
    mock.timers.tick(499);
    await flush();
    assert.equal(t.starts, 1);
    mock.timers.tick(1);
    await flush();
    assert.equal(t.starts, 2);
    h.stop();
    await t.finish();
  } finally {
    mock.timers.reset();
  }
});

test("p12_24_a_second_start_of_the_same_kind_stops_the_first_and_never_runs_two_requests_together", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const t = tracker();
    P.startPoll("c", t.fn, { intervalMs: 1000 });
    await flush();
    assert.equal(t.starts, 1);
    P.startPoll("c", t.fn, { intervalMs: 1000 });
    await flush();
    assert.equal(t.starts, 1, "the new poll waits for the request in flight");
    await t.finish();
    assert.equal(t.starts, 2);
    assert.equal(t.max, 1);
    mock.timers.tick(1000);
    await flush();
    assert.equal(t.starts, 2, "the first poll is stopped: its request in flight is the second poll's");
    await t.finish();
    mock.timers.tick(1000);
    await flush();
    assert.equal(t.starts, 3);
    assert.equal(t.max, 1);
    P.stopPoll("c");
    await t.finish();
  } finally {
    mock.timers.reset();
  }
});

test("p12_24_the_handle_of_an_old_start_does_not_stop_the_new_start", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const t = tracker();
    const old = P.startPoll("d", t.fn, { intervalMs: 1000 });
    await flush();
    await t.finish();
    const fresh = P.startPoll("d", t.fn, { intervalMs: 1000 });
    await flush();
    old.stop();
    await t.finish();
    mock.timers.tick(1000);
    await flush();
    assert.equal(t.starts, 3);
    fresh.stop();
    await t.finish();
  } finally {
    mock.timers.reset();
  }
});

test("p12_24_each_kind_has_its_own_request_in_flight", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const a = tracker();
    const b = tracker();
    const ha = P.startPoll("e1", a.fn, { intervalMs: 1000 });
    const hb = P.startPoll("e2", b.fn, { intervalMs: 1000 });
    await flush();
    assert.equal(a.starts, 1);
    assert.equal(b.starts, 1);
    ha.stop();
    hb.stop();
    await a.finish();
    await b.finish();
  } finally {
    mock.timers.reset();
  }
});

test("p12_24_an_error_goes_to_onerror_and_the_poll_goes_on", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const errors = [];
    let n = 0;
    const h = P.startPoll(
      "f",
      async () => {
        n += 1;
        throw new Error(`boom ${n}`);
      },
      { intervalMs: 1000, onError: (e) => errors.push(e.message) },
    );
    await flush();
    mock.timers.tick(1000);
    await flush();
    assert.deepEqual(errors, ["boom 1", "boom 2"]);
    h.stop();
  } finally {
    mock.timers.reset();
  }
});

test("p12_24_a_poll_with_immediate_false_waits_for_the_interval", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const t = tracker();
    const h = P.startPoll("g", t.fn, { intervalMs: 1000, immediate: false });
    await flush();
    assert.equal(t.starts, 0);
    mock.timers.tick(1000);
    await flush();
    assert.equal(t.starts, 1);
    h.stop();
    await t.finish();
  } finally {
    mock.timers.reset();
  }
});

test("p12_24_now_asks_for_a_request_in_place_of_the_wait_and_does_nothing_in_flight", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const t = tracker();
    const h = P.startPoll("h", t.fn, { intervalMs: 5000 });
    await flush();
    h.now();
    await flush();
    assert.equal(t.starts, 1, "a request is in flight");
    await t.finish();
    h.now();
    await flush();
    assert.equal(t.starts, 2);
    assert.equal(t.max, 1);
    h.stop();
    await t.finish();
  } finally {
    mock.timers.reset();
  }
});

test("p12_24_the_interval_is_an_integer_from_100_to_60000", () => {
  for (const bad of [undefined, 0, 99, 60001, 1.5, "1000", NaN]) {
    assert.throws(() => P.startPoll("i", async () => {}, { intervalMs: bad }), /intervalMs/);
  }
  assert.throws(() => P.startPoll("", async () => {}, { intervalMs: 1000 }), /kind/);
});

test("p12_4_coalesce_runs_one_call_at_a_time_and_sends_the_newest_state_after_the_answer", async () => {
  const calls = [];
  const gates = [];
  let running = 0;
  let max = 0;
  const send = P.coalesce(async (state) => {
    calls.push(state);
    running += 1;
    max = Math.max(max, running);
    const d = deferred();
    gates.push(d);
    await d.promise;
    running -= 1;
    return `answer for ${state}`;
  });
  const first = send("s1");
  await flush();
  const second = send("s2");
  const third = send("s3");
  const fourth = send("s4");
  await flush();
  assert.deepEqual(calls, ["s1"], "one request in flight");
  gates[0].resolve();
  assert.equal(await first, "answer for s1");
  await flush();
  assert.deepEqual(calls, ["s1", "s4"], "the newest state goes, the states between are dropped");
  gates[1].resolve();
  assert.equal(await second, "answer for s4");
  assert.equal(await third, "answer for s4");
  assert.equal(await fourth, "answer for s4");
  await flush();
  assert.equal(max, 1);
  const fifth = send("s5");
  await flush();
  assert.deepEqual(calls, ["s1", "s4", "s5"]);
  gates[2].resolve();
  await fifth;
});

test("p12_4_coalesce_gives_the_error_to_the_callers_of_the_call_and_goes_on", async () => {
  let n = 0;
  const send = P.coalesce(async (x) => {
    n += 1;
    if (x === "bad") throw new Error("failed");
    return x;
  });
  await assert.rejects(send("bad"), /failed/);
  assert.equal(await send("ok"), "ok");
  assert.equal(n, 2);
});
