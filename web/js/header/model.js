// The pure parts of the header (12.2): the state dot and the text of the brand.

// The dot of the state of the pair (12.2). `state` is the member `state` of the pair view (5.10).
const DOTS = {
  starting: ["dot dot--run dot--pulse", "Starting"],
  running: ["dot dot--run dot--pulse", "Running"],
  failed: ["dot dot--bad", "Failed"],
  lost: ["dot dot--bad", "Lost"],
  passed: ["dot dot--ok", "Passed"],
  idle: ["dot dot--idle", "No run"],
  canceled: ["dot dot--idle", "Stopped"],
};

export const DOT_STATES = Object.freeze(Object.keys(DOTS));

// {cls, word} for a state. A state that 4.36 does not name is a defect of the server: the dot is grey and the word is the state.
export function dotOf(state) {
  const row = DOTS[state];
  return row ? { cls: row[0], word: row[1] } : { cls: "dot dot--idle", word: String(state) };
}

// The text of the brand: the version and the build that the session gives (5.8).
export const brandText = (session) => `${session.version}:${session.build}`;
