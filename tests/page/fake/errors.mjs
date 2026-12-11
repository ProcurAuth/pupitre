// SPDX-License-Identifier: MIT OR Apache-2.0
// The error answers of 5.4. `message` is a fixed English text of the code. It never holds a value of the request.

/** The status, the fixed message and whether the code is retryable (the codes of 503 except `store_over_limit`). */
const TABLE = {
  bad_request: [400, 'The request does not have the shape of its route.'],
  invalid_options_request: [400, 'The options request is not valid.'],
  unauthenticated: [401, 'No valid token.'],
  forbidden: [403, 'The action is not permitted.'],
  approval_cannot_wait: [403, ''],
  ceiling_exceeded: [403, 'The run has more hosts than the ceiling.'],
  apply_disabled: [403, 'Apply is off in the mode open.'],
  cross_site_request: [403, 'The write comes from another site.'],
  read_only_store: [403, 'The store is read-only.'],
  wrong_channel: [403, 'The channel does not match the run.'],
  not_found: [404, 'Not found.'],
  method_not_allowed: [405, 'The method is not allowed for this path.'],
  request_timeout: [408, 'The body is too slow.'],
  conflict: [409, 'The file changed after your read.'],
  already_exists: [409, 'The item exists already.'],
  host_busy: [409, 'A live run holds a host of the request.'],
  runner_busy: [409, 'The cap of live runs is reached.'],
  seal_key_changed: [409, 'The sealed inputs use another seal key.'],
  run_finished: [409, 'The run has ended.'],
  payload_too_large: [413, 'The body is above its cap.'],
  uri_too_long: [414, 'The request target is too long.'],
  unsupported_media_type: [415, 'The content type is not supported.'],
  misdirected_request: [421, 'The header Host is not on the list.'],
  invalid_file: [422, 'The text of the file is not valid.'],
  edit_unsupported: [422, 'The file or the value cannot take a value edit.'],
  file_refused: [422, 'A file of the run is refused.'],
  invalid_run_request: [422, 'The run request is not valid.'],
  invalid_key: [422, 'The stored key is not valid.'],
  limit_exceeded: [422, 'A count or a size is above a limit.'],
  plan_failed: [422, 'The helper cannot make the plan.'],
  precondition_required: [428, 'The write has no precondition header.'],
  headers_too_large: [431, 'The headers are too large.'],
  internal_error: [500, 'A defect that the code reports.'],
  server_busy: [503, 'The server has no room for the request.'],
  pdp_unavailable: [503, 'The PDP does not answer.'],
  store_unavailable: [503, 'The store does not answer.'],
  store_over_limit: [503, 'The store is above a limit.'],
  runner_unavailable: [503, 'No runner node holds the lease, or the runner is off.'],
};

/** An error of the API. `extra` holds the members that the code adds (`etag`, `value`, `errors`, `limit`, ...) and `headers`. */
export class ApiError extends Error {
  constructor(status, code, extra = {}) {
    super(code);
    if (!TABLE[code]) throw new Error(`unknown error code ${code}`);
    if (TABLE[code][0] !== status) throw new Error(`the code ${code} has the status ${TABLE[code][0]}, not ${status}`);
    this.status = status; this.code = code; this.extra = extra;
  }
}

/** The answer of an error: `{status, body, headers}`. */
export function errorBody(e) {
  const { headers = {}, ...members } = e.extra;
  if (e.code === 'approval_cannot_wait') return { status: e.status, body: { error: e.code }, headers };
  const retryable = e.status === 503 && e.code !== 'store_over_limit';
  const h = { ...headers };
  if (e.code === 'server_busy') h['Retry-After'] = '1';
  return { status: e.status, body: { error: e.code, message: TABLE[e.code][1], retryable, ...members }, headers: h };
}

export const ERROR_CODES = Object.freeze(Object.keys(TABLE));
