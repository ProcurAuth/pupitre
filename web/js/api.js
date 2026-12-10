// The client of the API of part 5 (12.1, 12.24). It calls only the routes of the table of 5.7. All paths are relative:
// the browser resolves them against <base href> (5.2). An error answer becomes an ApiError in the form of 5.4.
// This module imports no other module of the page, so each module can use it.

// A failed call. `code`, `message` and `retryable` are the members of 5.4. `extra` holds the other members of the body
// (`action`, `ceiling`, `limit`, `etag`, `value`, `hosts`, `errors`, `files`, `reason`). `status` is 0 when no HTTP answer came.
export class ApiError extends Error {
  constructor({ status, code, message, retryable = false, extra = {}, requestId = null, local = false }) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.retryable = retryable;
    this.extra = extra;
    this.requestId = requestId;
    this.local = local;
  }
}

// The codes that the page makes itself. 5.4 has no code for them.
export const LOCAL_CODES = Object.freeze({ network: "network_error", noSession: "no_session", badAnswer: "bad_answer", aborted: "aborted" });

export function isAbort(error) {
  return !!error && (error.name === "AbortError" || error.code === LOCAL_CODES.aborted);
}

// The routes that the page may call (5.7). A call to another route is a defect of the page and throws.
const NAME = "[A-Za-z0-9][A-Za-z0-9._-]{0,63}";
const RUN = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
export const ROUTES = Object.freeze([
  ["GET", /^api\/session$/],
  ["GET", /^api\/tree$/],
  ["POST", /^api\/pair$/],
  ["GET", /^api\/plan$/],
  ["GET", /^api\/matrix$/],
  ["GET", /^api\/options$/],
  ["GET", /^api\/files$/],
  ["PUT", /^api\/files$/],
  ["PATCH", /^api\/files$/],
  ["POST", /^api\/files$/],
  ["GET", /^api\/rules$/],
  ["GET", /^api\/runs$/],
  ["POST", /^api\/runs$/],
  ["GET", new RegExp(`^api/runs/${RUN}$`)],
  ["GET", new RegExp(`^api/runs/${RUN}/events$`)],
  ["GET", new RegExp(`^api/runs/${RUN}/output$`)],
  ["POST", new RegExp(`^api/runs/${RUN}/signer$`)],
  ["POST", new RegExp(`^api/runs/${RUN}/cancel$`)],
  ["GET", /^api\/seal-key$/],
  ["GET", /^api\/keys$/],
  ["GET", new RegExp(`^api/keys/${NAME}$`)],
  ["PUT", new RegExp(`^api/keys/${NAME}$`)],
  ["DELETE", new RegExp(`^api/keys/${NAME}$`)],
]);

// The state of the client. `sessionLoaded` is set by session.js: before the session answers, the page sends no write (12.1).
// A 401 stops each write until an answer with a success status comes (12.20).
const client = { sessionLoaded: false, unauthenticated: false, online: true };
const listeners = new Set();

export function setSessionLoaded(value) {
  client.sessionLoaded = value === true;
}

// For the tests and for a page reload without a new load: set the client to its first state.
export function resetClient() {
  client.sessionLoaded = false;
  client.unauthenticated = false;
  client.online = true;
  listeners.clear();
}

export const isOnline = () => client.online;

// Call `fn(online)` when the network goes away or comes back. It gives back a function that removes the listener.
export function onNetwork(fn) {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

function setOnline(value) {
  if (client.online === value) return;
  client.online = value;
  for (const fn of [...listeners]) fn(value);
}

// The fixed texts of an answer that has no body of the form of 5.4 (7.5: a bare 400 or 431, a proxy answer).
const STATUS_CODES = { 400: "bad_request", 401: "unauthenticated", 403: "forbidden", 404: "not_found", 405: "method_not_allowed", 408: "request_timeout", 413: "payload_too_large", 414: "uri_too_long", 415: "unsupported_media_type", 421: "misdirected_request", 428: "precondition_required", 431: "headers_too_large", 503: "server_busy" };

function statusText(status) {
  return `The server answered with the status ${status}.`;
}

async function readError(response) {
  const requestId = response.headers.get("X-Request-Id");
  let body = null;
  try {
    body = await response.json();
  } catch (error) {
    body = null;
  }
  if (!body || typeof body !== "object" || Array.isArray(body) || typeof body.error !== "string") {
    return new ApiError({
      status: response.status,
      code: STATUS_CODES[response.status] || (response.status >= 500 ? "internal_error" : "bad_request"),
      message: statusText(response.status),
      retryable: response.status === 503,
      requestId,
    });
  }
  const { error: code, message, retryable, ...extra } = body;
  return new ApiError({
    status: response.status,
    code,
    message: typeof message === "string" ? message : statusText(response.status),
    retryable: retryable === true,
    extra,
    requestId,
  });
}

// The query string of a GET: an object of names and values. null, undefined and "" are left out. An array joins with commas.
export function queryString(params) {
  const parts = [];
  for (const [key, value] of Object.entries(params || {})) {
    if (value === undefined || value === null || value === "") continue;
    const text = Array.isArray(value) ? value.join(",") : String(value);
    parts.push(`${encodeURIComponent(key)}=${encodeURIComponent(text)}`);
  }
  return parts.length ? `?${parts.join("&")}` : "";
}

// The header of an overwrite of a file (5.5) and the header of a create.
export const ifMatch = (etag) => ({ "If-Match": `"${etag}"` });
export const ifNoneMatch = () => ({ "If-None-Match": "*" });

const isWrite = (method, path) => method !== "GET" && !(method === "POST" && path === "api/pair");

function checkRoute(method, path) {
  if (typeof path !== "string" || path.startsWith("/") || /[?#]/.test(path) || path.split("/").includes("..")) {
    throw new Error(`api: the path ${JSON.stringify(path)} is not a relative route path.`);
  }
  if (!ROUTES.some(([m, re]) => m === method && re.test(path))) throw new Error(`api: ${method} ${path} is not a route of 5.7.`);
}

// One call. For GET, `body` is the object of query parameters. For the other methods, it is the value that becomes the JSON body.
// `headers` adds headers. For a method other than GET, `options.query` is an object that becomes the query string. `options.signal` is an AbortSignal. With `options.raw`, the answer is {status, headers, bytes} and the body is not read as JSON.
async function call(method, path, body, headers, options) {
  checkRoute(method, path);
  const write = isWrite(method, path);
  if (write && !client.sessionLoaded) {
    throw new ApiError({ status: 0, code: LOCAL_CODES.noSession, message: "The session is not loaded. The page sends no write.", local: true });
  }
  if (write && client.unauthenticated) {
    throw new ApiError({ status: 0, code: "unauthenticated", message: "The session ended. The page sends no write.", local: true });
  }
  const opts = options || {};
  const init = { method, headers: { Accept: opts.raw ? "*/*" : "application/json", ...(headers || {}) }, credentials: "same-origin", cache: "no-store" };
  if (opts.signal) init.signal = opts.signal;
  let url = path;
  if (method === "GET") {
    url += queryString(body);
  } else {
    init.headers["Content-Type"] = "application/json";
    if (body !== undefined) init.body = JSON.stringify(body);
    if (opts.query) url += queryString(opts.query);
  }
  let response;
  try {
    response = await globalThis.fetch(url, init);
  } catch (error) {
    if (isAbort(error)) throw new ApiError({ status: 0, code: LOCAL_CODES.aborted, message: "The request was cancelled.", local: true });
    setOnline(false);
    throw new ApiError({ status: 0, code: LOCAL_CODES.network, message: "The server is not reachable.", retryable: true, local: true });
  }
  setOnline(true);
  if (!response.ok) {
    const error = await readError(response);
    if (response.status === 401) client.unauthenticated = true;
    throw error;
  }
  client.unauthenticated = false;
  if (opts.raw) {
    return { status: response.status, headers: response.headers, bytes: new Uint8Array(await response.arrayBuffer()) };
  }
  try {
    return await response.json();
  } catch (error) {
    if (isAbort(error)) throw new ApiError({ status: 0, code: LOCAL_CODES.aborted, message: "The request was cancelled.", local: true });
    throw new ApiError({ status: response.status, code: LOCAL_CODES.badAnswer, message: "The answer is not valid JSON.", requestId: response.headers.get("X-Request-Id") });
  }
}

export const api = Object.freeze({
  get: (path, query, headers, options) => call("GET", path, query, headers, options),
  post: (path, body, headers, options) => call("POST", path, body, headers, options),
  put: (path, body, headers, options) => call("PUT", path, body, headers, options),
  patch: (path, body, headers, options) => call("PATCH", path, body, headers, options),
  del: (path, body, headers, options) => call("DELETE", path, body, headers, options),
});
