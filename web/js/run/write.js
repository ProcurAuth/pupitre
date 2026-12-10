// The write of one value (5.16, 2.13). It sends a PATCH of api/files with the query `path`.
// The client of api.js keeps its rules: no write before the session is loaded, and the error answer becomes an ApiError of 5.4.
// It gives {etag, line, unchanged} or throws an ApiError.

import { api } from "../api.js";
import { session } from "../session.js";

// `form` is the closed target of 5.16. `expected` is the value that the page read, or undefined when it read none.
export async function patchValue(path, form, value, expected) {
  session();
  const body = { target: form, value };
  if (expected !== undefined && expected !== null) body.expected = expected;
  return (await api.patch("api/files", body, undefined, { query: { path } })) || {};
}
