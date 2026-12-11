# Pupitre specification, part 5: API

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 5. API

### 5.1 The listeners

Pupitre opens two listeners. Both use plain HTTP/1.1. Pupitre has no TLS on its listeners: the edge or the proxy does TLS.

| Listener | Key | Routes |
|---|---|---|
| Main | `server.listen` | The page, the static files, the API and the two ProcurAuth routes |
| Ops | `server.ops_listen` | `/livez`, `/readyz` and `/metrics` (5.27) |

The two listeners have different ports (6.8). The edge MUST NOT reach the ops listener (7.2). Each instance opens both listeners and serves each route of the API (4.1).

### 5.2 The root and the path prefix

Pupitre serves each route of the main listener from the root `/`. The route `/api/session` has the path `/api/session`. A path that is not a route gives `404 not_found`. The routes of the ops listener have no prefix.

Pupitre has no key for a path prefix. A proxy can publish Pupitre under a prefix, for example `/pupitre/`. These rules apply:

1. The proxy MUST remove the prefix of each request before it calls Pupitre. The address `/pupitre/api/session` reaches Pupitre as `/api/session`.
2. One Pupitre can have two or more prefixes at the same time. Pupitre cannot tell which prefix a request used.
3. The page uses relative URLs only. The `<base href>` of the shell comes from the path of the request (5.28). The page thus stays under the prefix of its address.
4. The header `Location` of a created run is relative to the request (5.21).
5. The address `/pupitre` with no final `/` is a matter of the proxy. The proxy MUST redirect it to `/pupitre/`. Pupitre cannot tell `/pupitre` from `/pupitre/`, because the proxy sends `/` for both.
6. A proxy that keeps the prefix is an error. Pupitre then gets `/pupitre/api/session`, which is not a route, and answers `404 not_found`. The page cannot load its files.
7. The two ProcurAuth routes are at the root, with no prefix (5.26).
8. The origin serves only this Pupitre (7.2 rule 15). A prefix on a host that serves another application is outside the security model.
9. Pupitre reads no header that names a prefix, for example `X-Forwarded-Prefix`.

Each request of the main listener also needs a header `Host` that `server.allowed_hosts` lists (7.4). Else the answer is `421 misdirected_request`.

### 5.3 Common rules

- **Request body.** A request body is JSON. It needs `Content-Type: application/json`, with an optional parameter `charset=utf-8` (7.4). Another type gives `415 unsupported_media_type`. A body above `server.max_request_bytes` gives `413 payload_too_large` (7.10).
- **Floats.** A JSON answer holds no number with a fraction (2.10). A value of the type `float` is a JSON text. It is the shortest decimal text that reads back as the same 64-bit number, for example `"0.5"`, or `"1000.0"` for `1e3`. A value of this type is read-only (10.12, 12.13, 12.14), so no request holds one.
- From 0.0001 to 10^16, the text of a float has a point and one or more digits after it. Else it has the form `<digits>e<exponent>`, for example `"1e16"` or `"1.5e-7"`. Zero is `"0.0"` or `"-0.0"`. The special values are `".inf"`, `"-.inf"` and `".nan"`.
- **Strict reader.** The strict reader of 2.10 reads each body. A body that the reader refuses gives `400 bad_request`. A member that the route does not name gives `400 bad_request`. A member of the wrong type gives `400 bad_request`.
- **A read with a body.** A route that reads but needs a body uses `POST` and has no side effect. Only `POST /api/pair` is such a route (5.10).
- **Answers.** An answer of `/api/` has `Content-Type: application/json; charset=utf-8` and `Cache-Control: no-store`. The output of a run is the one exception (5.20). The body is compact JSON, with no line end and no space.
- **Members.** A member that this part marks as optional is absent when it has no value. A member that this part writes with `| null` is always present. The options route writes `null` as P 5.8 says.
- **Methods.** A known path with another method gives `405 method_not_allowed` and an `Allow` header. `OPTIONS` gives `405` with no CORS header. `HEAD` of a `GET` route gives the headers of the `GET` and no body.
- **Request id.** Each answer has `X-Request-Id`: the id that Pupitre gives to the request. The log lines of the request have the same id.
- **Query parameters.** A query parameter that the route does not name gives `400 bad_request`. A parameter that comes two times gives `400 bad_request`. A value outside its range gives `400 bad_request`. Pupitre never changes the value. The options route follows its own rule (3.16).
- **Paths and names.** A `path` is a path in the volume, relative to its root. A `path` or a name that breaks 2.1 gives `400 bad_request`. A write to a path above `limits.max_file_depth` gives `422 limit_exceeded` (2.30). An unknown inventory, playbook, file or run gives `404 not_found` (3.14).
- **Times.** A time is a text in the form `2026-11-24T10:00:00.000Z`.
- **Base64.** Each base64 text of the API uses the standard alphabet with padding. The cursor of 5.6 is the one exception.
- **The runner is off.** With `runner.enabled = false`, the routes of 5.19 to 5.25 give `404 not_found` (3.3).
- **No server key store.** With `runner.server_key_store = false`, the routes of 5.25 give `404 not_found` with no question (3.3).
- **The page shell.** The page shell ignores its query string (12.19).

### 5.4 Errors

An error answer has this body:

```json
{"error":"conflict","message":"The file changed after your read.","retryable":false,"etag":"<64 hex>"}
```

- `error` is a code of the table below. `message` is a fixed English text of the code. It never holds a value of the request, a detail of the PDP, a path of the server or a secret.
- `retryable` is `true` only for the codes of 503. The code `store_over_limit` is the one code of 503 with `retryable` false.
- Some codes add members. The table gives them.
- The code `internal_error` is for a defect that the code finds and reports. The release build uses `panic = "abort"`, so a panic in a handler stops the process. It gives no `500` and no other answer, and a supervisor MUST restart Pupitre (7.13).
- The code `server_busy` has the header `Retry-After: 1`.
- The one exception to the body form is `approval_cannot_wait`. Its body is exactly `{"error":"approval_cannot_wait"}` (P 17.7a).

| Status | Code | Members | Cause |
|---|---|---|---|
| 400 | `bad_request` | | A request that does not have the shape of its route (5.3) |
| 400 | `invalid_options_request` | | A query of the options route that is not valid (3.16) |
| 401 | `unauthenticated` | | No valid token (3.4) |
| 403 | `forbidden` | `action` | The PDP refuses the action (3.21). `action` is the name of the action |
| 403 | `approval_cannot_wait` | | The PDP asks for an approval (3.19) |
| 403 | `ceiling_exceeded` | `ceiling`, `limit` | More hosts than the effective `max_hosts` (3.11, 4.4) |
| 403 | `apply_disabled` | | The mode `open` with `runner.allow_apply_in_open_mode = false` (3.22, 4.4) |
| 403 | `cross_site_request` | | A write that comes from another site (7.4) |
| 403 | `read_only_store` | | A write of a file with `storage.read_only = true` (2.32, 3.13). `retryable` is `false`. The message is `The store is read-only.` |
| 403 | `wrong_channel` | | The channel of the signer route does not match the run (4.24) |
| 404 | `not_found` | | An unknown route, file, inventory, playbook, run or key. Also a node that the caller cannot see (3.14) |
| 405 | `method_not_allowed` | | 5.3 |
| 408 | `request_timeout` | | The body is too slow (7.10) |
| 409 | `conflict` | `etag`, `value` | The file changed after the read of the caller (5.5, 2.12). For a value edit, `value` is the current value (2.13). For a Stop (5.23), the answer has no `etag` |
| 409 | `already_exists` | | A create where the file, the key or the host name exists (2.13, 2.14, 5.25) |
| 409 | `host_busy` | `hosts` | A live run holds a host of the request (4.5). `hosts` is a list of `{host, run}` |
| 409 | `runner_busy` | `limit` | The cap of live runs is reached (4.6). `limit` is the cap |
| 409 | `seal_key_changed` | | The sealed inputs use another seal key (4.9, 5.24) |
| 409 | `run_finished` | | A stop or a reply for a run that has ended (4.24, 4.29) |
| 413 | `payload_too_large` | | A body above its cap (7.10) |
| 414 | `uri_too_long` | | The request target is too long (7.10) |
| 415 | `unsupported_media_type` | | 5.3 |
| 421 | `misdirected_request` | | The header `Host` is not on the list (7.4) |
| 422 | `invalid_file` | `errors` | The text of a file is not valid (2.4, 2.13, 2.14) |
| 422 | `edit_unsupported` | `reason` | The file or the value cannot take a value edit (2.13) |
| 422 | `file_refused` | `files` | A file of the run is refused (2.7, 4.4). `files` is a list of `{path, rules}` |
| 422 | `invalid_run_request` | `errors` | The run request is not valid (4.4) |
| 422 | `invalid_key` | `errors` | The stored key is not valid (5.25, 11.5) |
| 422 | `limit_exceeded` | `limit` | A count or a size is above a limit (7.10). `limit` is the key or the name of the limit |
| 422 | `plan_failed` | `reason` | The helper cannot make the plan of the pair (10.20). `reason` is a reason of 10.20 other than `limit` |
| 428 | `precondition_required` | | A write has no precondition header (5.5) |
| 431 | `headers_too_large` | | The headers are too large (7.10) |
| 500 | `internal_error` | | A defect. The log has the details |
| 503 | `server_busy` | | The server has no room for the request (7.10) |
| 503 | `pdp_unavailable` | | The PDP does not answer (3.18) |
| 503 | `store_unavailable` | | The store does not answer (2.11) |
| 503 | `store_over_limit` | `limit` | The store is above a limit. Not retryable (2.30) |
| 503 | `runner_unavailable` | | No runner node holds the lease, or the runner is off (4.7) |

An item of `errors` has `path`, `message` and an optional `line`. `path` is a key path, a member, a file path or a parameter name. `line` is a line of a file, from 1. A list has 100 items at most. Then it has one item with the path `""` and the message `and <n> more errors`.

### 5.5 Etags and preconditions

- `GET /api/files` gives the header `ETag: "<etag>"`. The `<etag>` is the etag of 2.8, in double quotes. The answer body has the same value in the member `etag`, with no quotes.
- `PUT /api/files` needs exactly one precondition header. `If-None-Match: *` creates a file. `If-Match: "<etag>"` overwrites a file.
- A `PUT` with no precondition header gives `428 precondition_required`. A `PUT` with two headers, or with a value of another form, gives `400 bad_request`.
- A `PUT` with `If-Match` that does not equal the etag of the file gives `409 conflict` with the current `etag`. A `PUT` with `If-Match` for a file that does not exist gives `404 not_found`.
- A `PUT` with `If-None-Match: *` for a file that exists gives `409 already_exists`.
- `PATCH /api/files` has its own compare and set (5.16). It takes no precondition header. A `PATCH` with such a header gives `400 bad_request`.
- `PUT /api/keys/{name}` needs `If-None-Match: *`. It cannot overwrite a key. The rules are the same as for a file: no header gives `428`, another form gives `400`, a key that exists gives `409 already_exists`.

### 5.6 Lists

A list route takes `limit` and `after`. `limit` is an integer from 1 to `server.max_page_items` (6.8). Absent, it is `server.max_page_items`. A value above the bound gives `400 bad_request`. `after` is the `next` value of the previous answer.

The answer is `{"items": [...], "next": "<cursor>"}`. The member `next` is absent on the last page. Only `GET /api/runs` is a list route (5.19).

A cursor is the base64url text, with no padding, of a body and a tag. It has 1,024 bytes at most. The body is `<list>` U+000A `<created_at>` U+000A `<id>`. The last two values are those of the last item of the page.

The tag is the HMAC-SHA256 with the cursor key (2.27). Its input is four parts: the list, the identity of the caller (3.4), the filter and the body. Each part is its length as 4 bytes big-endian, then its bytes. The filter is the pair of the query parameters `inventory` and `playbook`.

A cursor that the route did not make for the same identity and the same filter gives `400 bad_request`. A cursor with a changed body gives `400 bad_request`. All instances have the same cursor key, so a cursor works on each instance.

### 5.7 The route table

Each route has one row. The column Action gives the PEP action (3.9). The column Node gives the node of the request (3.10). The column Errors gives the codes of 5.4 that the route can give besides the common codes. The common codes are `bad_request`, `unauthenticated`, `forbidden`, `not_found`, `approval_cannot_wait`, `internal_error` and the codes of 503. The codes of the listener of 5.3 also apply to each route.

| Method and path | Action | Node | Request | Answer | Errors |
|---|---|---|---|---|---|
| `GET /api/session` | none (3.20) | none | none | The session (5.8) | none |
| `GET /api/tree` | `file.read` | volume, inventories (display filter, 3.15) | none | The tree (5.9) | none |
| `POST /api/pair` | `file.read` | volume and inventory | Body `inventory`, `playbook`, `hosts?`, `vars?` | The pair (5.10) | `limit_exceeded`, `plan_failed`, `payload_too_large` |
| `GET /api/plan` | `file.read` | volume and inventory | Query `inventory`, `playbook`, `host?`, `run?` | The plan (5.11) | `limit_exceeded`, `plan_failed` |
| `GET /api/matrix` | `file.read` | volume and inventory | Query `inventory`, `playbook`, `hosts` | The host variables (5.12) | `limit_exceeded`, `plan_failed` |
| `GET /api/options` | `file.read` | volume and inventory | Query `inventory`, `playbook`, `hosts?` | The Ansible options (5.13) | `limit_exceeded`, `plan_failed` |
| `GET /api/files` | `file.read` | volume or inventory | Query `path`, `inventory?`, `playbook?`, `host?` | The file (5.14) | none |
| `PUT /api/files` | `file.write` | volume or inventory | Query `path`. Body `text`. Header `If-Match` or `If-None-Match` | `{etag, refused, problems}` (5.15) | `conflict`, `already_exists`, `invalid_file`, `limit_exceeded`, `payload_too_large`, `precondition_required`, `read_only_store` |
| `PATCH /api/files` | `file.write` | volume or inventory | Query `path`. Body `target`, `value`, `expected`, `if_match?` | `{etag, line, unchanged}` (5.16) | `conflict`, `already_exists`, `edit_unsupported`, `invalid_file`, `limit_exceeded`, `payload_too_large`, `read_only_store` |
| `POST /api/files` | `file.write` | volume or inventory | Body `files` | `201 {created}` (5.17) | `already_exists`, `invalid_file`, `limit_exceeded`, `payload_too_large`, `read_only_store` |
| `GET /api/rules` | `file.read` | volume | none | The rules (5.18) | none |
| `GET /api/runs` | `file.read` | inventory | Query `inventory`, `playbook`, `limit?`, `after?` | A page of run summaries (5.19) | none |
| `GET /api/runs/{r}` | `file.read` | inventory of the run | none | The run record (5.19) | none |
| `GET /api/runs/{r}/events` | `file.read` | inventory of the run | Query `after?`, `limit?` | Event lines (5.20) | none |
| `GET /api/runs/{r}/output` | `file.read` | inventory of the run | Query `offset?`, `limit?` | Output bytes (5.20) | none |
| `POST /api/runs` | `run.check` or `run.apply` | pair | The run request (5.21) | `201` with the start answer (5.21) | `invalid_run_request`, `limit_exceeded`, `ceiling_exceeded`, `apply_disabled`, `plan_failed`, `file_refused`, `seal_key_changed`, `host_busy`, `runner_busy`, `payload_too_large` |
| `POST /api/runs/{r}/signer` | none: the channel (3.20, 4.24) | none | Body `channel`, `after`, `replies` | `{state, requests}` (5.22) | `wrong_channel`, `run_finished`, `payload_too_large` |
| `POST /api/runs/{r}/cancel` | the action of the run mode | pair of the run | none | The run record (5.23) | `run_finished`, `conflict` |
| `GET /api/seal-key` | none (3.20) | none | none | The seal key (5.24) | none |
| `GET /api/keys` | `key.read` | service | none | `{items}` (5.25) | none |
| `GET /api/keys/{name}` | `key.read` | service | none | One stored key with its blob (5.25) | none |
| `PUT /api/keys/{name}` | `key.write` | service | Body `type`, `public_key`, `fingerprint`, `blob`. Header `If-None-Match: *` | `201` with the key (5.25) | `already_exists`, `invalid_key`, `limit_exceeded`, `payload_too_large`, `precondition_required` |
| `DELETE /api/keys/{name}` | `key.write` | service | none | `{}` (5.25) | none |
| `GET /.well-known/procurauth/actions` | none, no token (3.12) | none | none | The action document (5.26) | none |
| `GET /.well-known/procurauth/resources` | The questions of 3.16 | none | Query of 3.16 | The children of a node (5.26) | `invalid_options_request` |
| `GET /` | none (3.20) | none | none | The page shell (5.28) | none |
| `GET /static/{build}/{file}` | none (3.20) | none | none | A static file (5.28) | none |
| `GET /livez` | none, no token (3.20) | none | none | The ops listener (5.27) | none |
| `GET /readyz` | none, no token (3.20) | none | none | The ops listener (5.27) | none |
| `GET /metrics` | none, no token (3.20) | none | none | The ops listener (5.27) | none |

The last three routes are on the ops listener (5.1). Each other route is at the root of the main listener (5.2). `HEAD` works for each `GET` route (5.3). No other route exists. No route deletes a file.

### 5.8 The session

`GET /api/session` gives the facts that the page needs. It asks only the question `access` (3.20). It gives no user name and no identity of the caller.

```json
{
  "version": "0.1.3",
  "build": "4e1c7a0b93d2",
  "profile": "volume",
  "mode": "open",
  "read_only": false,
  "now": "2026-12-09T10:00:00.000Z",
  "runner": {"enabled": true, "execute": true, "allow_apply": true, "max_hosts": 50,
             "forks": 5, "run_timeout_s": 1800, "ssh_sign_timeout_s": 45, "signer_lost_grace_s": 300},
  "limits": {"max_file_bytes": 131072, "max_run_vars": 100, "max_run_value_bytes": 2048,
             "max_run_vars_bytes": 32768, "max_stored_keys": 32, "max_signatures_per_host": 8},
  "keys": {"types": ["ed25519", "rsa"], "rsa_min_bits": 3072, "require_passphrase": true,
           "min_kdf_rounds": 100, "server_store": true, "browser_store": true,
           "stored_max_age_s": 2592000}
}
```

The values above are examples. Each member is as follows:

- `version` is the version of Pupitre. `build` is the build id of the static files (5.28).
- `profile` is `volume` or `postgres` (1.3). `mode` is `open` or `authzen` (3.2).
- `read_only` is the value of `storage.read_only` (6.10). With `true`, the page hides each control that writes a file (12.3).
- `now` is the time of the server. The page computes ages from it.
- `runner.enabled` is the value of `runner.enabled` (6.12). `runner.execute` is the value of `runner.execute` of the instance that answers.
- `runner.allow_apply` is `true` in the mode `authzen`. In the mode `open`, it is the value of `runner.allow_apply_in_open_mode` (3.22).
- `runner.max_hosts`, `runner.forks`, `runner.run_timeout_s`, `runner.ssh_sign_timeout_s` and `runner.signer_lost_grace_s` are the values of the keys `runner.max_hosts`, `runner.forks`, `runner.run_timeout`, `runner.ssh_sign_timeout` and `runner.signer_lost_grace` (6.12). The three `_s` members are in seconds.
- `limits` holds the values of the keys with the same names in the block `limits` (6.14). `max_stored_keys` is present only when `keys.server_store` is `true`.
- `keys.types` is the value of `runner.key_types` (6.12). `keys.rsa_min_bits` is the value of `runner.key_rsa_min_bits`. It is present only when `types` holds `rsa`.
- `keys.require_passphrase`, `keys.min_kdf_rounds`, `keys.server_store` and `keys.browser_store` are the values of `runner.key_require_passphrase`, `runner.key_min_kdf_rounds`, `runner.server_key_store` and `runner.browser_key_store` (6.12).
- `keys.stored_max_age_s` is `runner.stored_key_max_age` in seconds. It is present only when `keys.server_store` or `keys.browser_store` is `true`.

With `runner.enabled = false`, `runner` is `{"enabled": false}` and `keys` is absent.

### 5.9 The tree

`GET /api/tree` gives the volume, the inventories and the playbooks. The Volume view (12.17) reads it and the member `read_only` of the session (5.8). It reads no other route.

```json
{
  "volume": {"id": "main", "profile": "volume", "path": "/srv/ansible", "rescan_interval_s": 5,
             "history_keep": 100, "inventories_dir": "inventories", "playbooks_dir": "playbooks",
             "revision": 17,
             "counts": {"playbooks": 2, "inventories": 2, "roles": 3, "files": 41, "refused": 1},
             "refused_files": [{"path": "roles/web/tasks/legacy.yml", "rules": ["A1"]}]},
  "inventories": [{"name": "production", "hosts_file": "inventories/production/hosts.yml"}],
  "playbooks": [{"path": "playbooks/site.yml"}]
}
```

- `volume.id` is the id of the volume (2.1). `volume.profile` is the profile.
- `volume.path` and `volume.rescan_interval_s` are present only in the profile `volume` (6.10).
- `volume.history_keep` is the value of `storage.volume.history_keep` (6.10). It is present only with `storage.read_only = false`.
- `volume.inventories_dir` and `volume.playbooks_dir` are the values of `storage.volume.inventories_dir` and `storage.volume.playbooks_dir` (6.10). The New menu makes its paths from them (12.15).
- `volume.revision` is the revision of the volume (2.17).
- `volume.counts` gives the counts of playbooks, inventories, roles, files and refused files of the volume.
- `volume.refused_files` lists each refused file with the ids of the rules that refuse it (2.7, 9.3).
- `inventories` lists each inventory with its `name` and the path of its hosts file, `hosts_file`.
- `playbooks` lists the path of each playbook.
- Each list is in the byte order of the name or of the path.

The display filter (3.15) removes the inventories that the caller cannot see. It also removes the files of these inventories from the counts and from the lists. It also hides the playbooks and the data of the Volume view, as 3.15 says.

- A subject for whom `file.read` with the match `subtree` is `false` on the volume node can see no part of the volume. The answer is then `403 forbidden` with the action `file.read` (3.14).

### 5.10 The pair

`POST /api/pair` gives the view of one pair. It reads only. It writes nothing and has no side effect. A `POST` is needed because the page sends typed values (5.3).

The request body has these members:

| Member | Type | Meaning |
|---|---|---|
| `inventory` | text | The name of the inventory (2.1) |
| `playbook` | text | The path of the playbook (2.1) |
| `hosts` | list of text, optional | The selected hosts. Absent means all targeted hosts. An empty list means no host |
| `vars` | list of `{name, value}`, optional | The typed values of the names that feed a `hosts:` pattern (10.10) |

A name in `hosts` that is not a host of the inventory gives `400 bad_request`. A name that `hosts` or `vars` holds two times also gives `400 bad_request`. A name in `vars` that does not feed a `hosts:` pattern gives `400 bad_request`. `vars` has the bounds of the Run variables of a run: `limits.max_run_vars`, `limits.max_run_value_bytes` and `limits.max_run_vars_bytes` (4.4, 6.14). Above a bound, the answer is `422 limit_exceeded`.

The answer has these members:

```json
{
  "state": "idle",
  "targeted": [{"host": "web-01", "groups": ["web"], "connection": "ssh", "user": "deploy",
                "user_source": {"file": "inventories/production/group_vars/all.yml", "line": 2},
                "state": "ok", "held_by": null, "last_failed": false}],
  "hosts_vars": ["target_group"],
  "hosts_unreadable": false,
  "vault_needed": false,
  "holds_hosts": false,
  "variables": [],
  "plays": [{"name": "update web", "file": "playbooks/site.yml", "line": 2, "keys": {"serial": "1"},
             "hosts_expr": "web", "batches": [["web-01"]], "forks": 5,
             "forks_source": {"source": "file", "file": "ansible.cfg", "line": 4}}],
  "used_files": [{"path": "playbooks/site.yml", "dynamic": false, "refused": false}],
  "refused_files": [],
  "problems_count": 0
}
```

- `state` is `idle` when the pair has no run. Else it is the status of the newest run of the pair (4.36).
- `targeted` lists the targeted hosts of the inventory, in inventory order. `groups` lists the groups of the host. `connection` is `ssh` or `local` (10.16).
- `targeted[].user` is the SSH user of the host (10.16). It is `null` for a host with connection `local`, or when no user is found. `user_source` is `{file, line}` or `null`.
- `targeted[].state` is the host state in the newest run that has this host in this inventory, for any playbook (4.27). It is `null` when no run has the host.
- `targeted[].held_by` is the id of the live run that holds the host (4.5), or `null`. `last_failed` is `true` when the newest run with the host failed on it.
- `hosts_vars` lists the names of the variables that feed a `hosts:` pattern. `hosts_unreadable` is `true` when a pattern cannot be read by Pupitre (10.10).
- `vault_needed` is `true` when the pair needs a vault password (10.18).
- `holds_hosts` is `true` when a Check of the pair holds its hosts (4.5). An Apply always holds its hosts.
- `variables` lists the Run variables (10.12). Each row has the members in the next table.
- `plays` lists the plays of the playbook. `keys` holds the rollout keys of the play as text (10.15). `batches` is a list of lists of host names. `forks` is an integer. `forks_source` is `{source, file, line}`, where `source` is `file`, `pupitre` or `default` (10.17). 10.15 gives the sense of `batches`, `forks` and `forks_source`.
- `used_files` lists the used files (10.11). `dynamic` is `true` when the path depends on a variable. `refused` is `true` when the file is refused.
- `refused_files` lists `{path, rules}` for each refused file of `used_files` and of the inventory files (2.7).
- `problems_count` is the count of the problems of the analysis (9.12) in these files. The problems of the plan (10.19) are not in this count.

| Member of a variable | Type | Meaning |
|---|---|---|
| `name` | text | The name of the variable |
| `type` | text | The type (10.12) |
| `value` | JSON or `null` | The value in the file. For a `prompt` variable, it is the `default:` of its entry. `null` when the variable has no value |
| `default` | JSON or `null` | The default value (10.12) |
| `required` | boolean | `true` when a value is necessary |
| `read_only` | boolean | `true` when the Run tab cannot edit the value (10.12) |
| `hidden` | boolean | `true` for a vault value. Then `value` is `null` (9.9) |
| `kind` | text | `play`, `prompt` or `spec` (10.12) |
| `role` | text or `null` | The role of a variable of kind `spec` |
| `description` | text or `null` | The description of the variable |
| `file` | text or `null` | The file that defines the variable |
| `line` | integer or `null` | The line in that file. `null` for a variable that the file does not give |
| `path` | list or `null` | The key path of the value in `file`, in the form `yaml` of 5.16. `null` when `read_only` is `true` |
| `host_mark` | `{host, file, line}` or `null` | The first selected host whose layer also defines the name (10.13) |

The caps of the answer are these. `targeted` has `limits.max_hosts_per_inventory` items at most (6.14). `variables` has `limits.max_run_vars` items at most. `plays` has the fixed cap of 7.10, and its `limit` is `plays in a pair answer`. A pair above a cap gives `422 limit_exceeded`. A failed plan gives the answers of 10.20.

### 5.11 The plan

`GET /api/plan` gives the outline of a pair. The query has these parameters:

| Parameter | Meaning |
|---|---|
| `inventory` | The name of the inventory. Necessary |
| `playbook` | The path of the playbook. Necessary |
| `host` | A host of the inventory. Optional. It gives the uses of each step for this host |
| `run` | A run id of this pair. Optional. It gives the outline of that run |

The answer is the outline of 10.8. With `host`, each step also has the member `uses` (10.6) for that host. With no `host`, `uses` is absent. With `run`, the plays and the steps are those that Pupitre stored for the run (2.26). A run that does not belong to the pair gives `404 not_found`.

The answer also has the member `problems`. It lists the problems of the plan (10.19), each in the form of 9.12. With `run`, the Run variables of the run are the layer `-e` (10.13). The list does not depend on `host`.

Example, cut to one play and one step. The member `problems` is empty here:

```json
{
  "ansible": "2.19.4",
  "files": {
    "playbooks/site.yml": "<64 hex>",
    "roles/app/defaults/main.yml": "<64 hex>",
    "roles/app/tasks/main.yml": "<64 hex>",
    "roles/app/templates/app.conf.j2": "<64 hex>"
  },
  "format": 1,
  "playbook": "playbooks/site.yml",
  "plays": [
    {
      "check_mode_off": false,
      "controller": false,
      "facts": "yes",
      "handlers": [],
      "hosts": "web",
      "name": "Deploy the application",
      "play": 1,
      "sets": [1],
      "steps": [
        {
          "action": "ansible.builtin.template",
          "defines": [{"how": "register", "name": "conf_file"}],
          "file": "roles/app/tasks/main.yml",
          "flags": ["notify"],
          "key": "<64 hex>",
          "line": 14,
          "name": "Write the configuration file",
          "role": "app",
          "sets": [1],
          "unknown": [],
          "uses": [
            {"fields": ["template"], "name": "app_config", "path": ["limits", "max_clients"]}
          ]
        }
      ],
      "unknown": []
    }
  ],
  "problems": [],
  "reserved": ["group_names", "groups", "hostvars", "inventory_hostname", "omit"],
  "sets": [
    {
      "file": "roles/app/defaults/main.yml",
      "id": 1,
      "role": "app",
      "source": "role_default",
      "variables": [
        {"line": 3, "name": "app_port", "value": {"kind": "integer", "text": "7443"}}
      ]
    }
  ],
  "status": "complete"
}
```

A `host` that is not a host of the inventory gives `400 bad_request`. A run with no stored plan gives `404 not_found`: the run did not reach step 5 of 4.8.

The outline has the caps of 10.23. A failed plan gives the answers of 10.20. This rule also applies to the stored plan of a run.

### 5.12 The host variables

`GET /api/matrix` gives the host variables of the selected hosts. The query has `inventory`, `playbook` and `hosts`. `hosts` is a list of host names with commas. It has 1 host or more.

```json
{
  "hosts": ["web-01", "db-01"],
  "sections": [{"kind": "host", "label": "host_vars", "path": "inventories/production/host_vars/",
                "rows": [{"name": "rpc_url", "type": "text", "description": null, "hidden": false,
                          "cells": {"web-01": {"value": "web-01.example.test:8899", "layer": "host_vars",
                                               "file": "inventories/production/host_vars/web-01.yml",
                                               "line": 3, "overrides": false, "play_wins": false}}}]}]
}
```

- `hosts` repeats the selected hosts in the order of the request.
- A section has `kind`, `label`, `path` and `rows`. `kind` is `host`, `group` or `role`. It tells where the variable is defined. `path` is the folder of the definitions.
- A row has `name`, `type`, `description`, `hidden` and `cells`. `type` is the type of 10.12. `description` is text or `null`. `hidden` is `true` for a vault value.
- `cells` has one cell for each host of `hosts`. A cell has `value`, `layer`, `file`, `line`, `overrides` and `play_wins`.
- `layer` is a layer name of 10.13. `overrides` is `true` when a host layer wins and the layer `role_defaults` also defines the name. `play_wins` is `true` when the layer `play_vars`, `play_vars_files` or `role_vars` also defines the name (10.13).
- `value` is a JSON value. It is `null` for a hidden row. A variable that a host does not define has no cell for that host.

`hosts` has `runner.max_hosts` names at most (6.12). With `runner.enabled = false`, the bound is `limits.max_hosts_per_inventory` (6.14). A list above the bound gives `422 limit_exceeded`. A name that is not a host of the inventory, or a name that the list holds two times, gives `400 bad_request`. A failed plan gives the answers of 10.20.

### 5.13 The Ansible options

`GET /api/options` gives the Ansible options of a pair. The query has `inventory`, `playbook` and `hosts`. `hosts` is optional. It is a list of host names with commas.

```json
{
  "options": [{"section": "defaults", "key": "forks", "type": "integer", "choices": null, "default": "5",
               "meaning": "Maximum number of forks Ansible will use to execute tasks on target hosts.", "value": "5", "set": true,
               "source": "file", "file": "ansible.cfg", "line": 4, "forced": false, "why": null,
               "permitted": true, "in_effect": true}],
  "connection": [{"host": "web-01", "user": "deploy",
                  "user_source": {"file": "inventories/production/group_vars/all.yml", "line": 2},
                  "key": "the key of the run"}]
}
```

- `options` lists the options of the effective `ansible.cfg` (4.12). 10.17 gives the sense of each member.
- `type` is the type name that ansible-core gives, with no change (10.17). Examples are `integer`, `int`, `boolean`, `bool`, `string`, `list` and `path`. `choices` is a list of text or `null`. `default` and `value` are text.
- `set` is `true` when the option has a value in a file or in the forced options. `source` is `file`, `pupitre` or `default` (10.17).
- `file` and `line` are present with the value, and they are `null` when `source` is not `file`.
- `forced` is `true` for a forced option (4.12). `why` is the reason of 4.12, or `null`. `in_effect` is `true` when the option applies to a run.
- `connection` has one row for each selected host that uses SSH, in the order of `hosts`. It has the cap of the connection rows of 7.10.
- `connection[].user` is the SSH user (10.16), or `null`. `user_source` is `{file, line}` or `null`. `key` is the fixed text `the key of the run`.

`hosts` has the same bound and the same rules as in 5.12. A failed plan gives the answers of 10.20.

### 5.14 Read a file

`GET /api/files?path=` gives one file. It has the optional parameters `inventory`, `playbook` and `host`. They ask the vars view. Give all three, or none. A request with one or two of them gives `400 bad_request`.

```json
{
  "path": "inventories/production/group_vars/all.yml",
  "class": "group_vars",
  "text": "---\nansible_user: deploy\n",
  "etag": "<64 hex>",
  "refused": false,
  "problems": [],
  "vars_view": {"host": "web-01", "items": [{"name": "ansible_user", "line": 2, "type": "text",
               "value": "deploy", "hidden": false, "wins": true, "layer": "group_vars_all",
               "shadowed_by": null}]}
}
```

- `class` is a class of 2.3. `text` is the text of the file (2.4). `etag` is the etag of 2.8. `refused` is `true` when the file is refused (2.7).
- `problems` lists the problems of the file, each in the form of 9.12.
- The text of a vault file is given as it is. It is cipher text (2.6). A vault value in a vars view is `hidden`.
- `vars_view` is present only with the parameters `inventory`, `playbook` and `host`, and only for a file that holds variables. `host` is the host of the view.
- An item has `name`, `line`, `type`, `value`, `hidden`, `wins`, `layer` and `shadowed_by`. `hidden` is `true` for a vault value, and then `value` is `null`.
- `wins` is `true` when the value of this file applies to the host. `layer` is a layer name of 10.13. `shadowed_by` is `{file, line, layer}` of the layer that wins, or `null`.
- The answer has the header `ETag` (5.5). A path in an excluded folder gives `404 not_found`.

### 5.15 Write a file

`PUT /api/files?path=` writes the whole text of one file. The body is `{"text": "<text>"}`. The request has `If-Match` or `If-None-Match: *` (5.5).

The answer is `200` for an overwrite and `201` for a create. The body is `{"etag": "<etag>", "refused": <boolean>, "problems": [...]}`. `etag` is the etag after the write. `refused` and `problems` are as in 5.14, for the written text.

- With `storage.read_only = true`, the route gives `403 read_only_store` (2.32, 3.13). It changes nothing.
- A write that makes the file refused is still written (2.12). The answer lists the problems.
- A text that breaks 2.4 gives `422 invalid_file` with `errors`. Pupitre writes nothing.
- A text above `limits.max_file_bytes` gives `422 limit_exceeded`. A file above `limits.max_volume_files`, `limits.max_file_depth` or `limits.max_volume_bytes` gives the same code (6.14).
- A body above `server.max_request_bytes` gives `413 payload_too_large`.
- A path in an excluded folder gives `404 not_found`.
- While the folder is above a limit (2.30), a write of 5.15, 5.16 or 5.17 gives `503 store_over_limit` with `limit`.

### 5.16 Edit one value

`PATCH /api/files?path=` changes one value of a file and keeps the rest of the file (2.13). The body has these members:

| Member | Meaning |
|---|---|
| `target` | The value to change. One closed form, see below |
| `value` | The value to write, as JSON. Absent with the form `host` |
| `expected` | The value that the page read at the target. Absent when the page read no value |
| `if_match` | The etag that the page read (5.5). Optional. Without it, step 3 of 2.13 compares only `expected` |

The member `target` has exactly one of these forms:

| Form | Meaning |
|---|---|
| `{"yaml": [0, "vars", "release"]}` | A key path in a YAML file. A text is a key of a map. An integer from 0 is the index of an item of a list |
| `{"ini_host": {"host": "web-01", "key": "ansible_port"}}` | A variable of a host in an INI hosts file |
| `{"ini_group": {"group": "web", "key": "ansible_port"}}` | A variable of a group in an INI hosts file |
| `{"cfg": {"section": "defaults", "key": "forks"}}` | An option in `ansible.cfg` |
| `{"host": {"group": "web", "name": "web-03"}}` | Add a host to a group of the hosts file |

A playbook has the list of its plays at its root. So a key path in a playbook starts with the index of the play, from 0. For example, `[0, "vars_prompt", 2, "default"]` is the `default` of the third entry of `vars_prompt` of the first play. A text on a list, or an integer on a map, gives `edit_unsupported`.

The answer is `200 {"etag": "<etag>", "line": <n>, "unchanged": <boolean>}`. `etag` is the etag of the file after the edit.

`line` is the line of the value, from 1. The server reads it in the bytes after the edit, or in the current bytes when `unchanged` is `true`. For the form `host`, it is the line of the new host. `unchanged` is `true` when the file already holds the value. Then Pupitre writes nothing and makes no version (2.15).

- 2.13 owns the rules of `expected` and `if_match`, the kinds of value and the splice. A change that the rules refuse gives `409 conflict` with the current `value` and `etag`.
- The form `host` with a host name that the file already has gives `409 already_exists` (2.13).
- The form `host` has no `value` and no `expected`. Such a member gives `400 bad_request` (5.3).
- A file or a value that cannot take a value edit gives `422 edit_unsupported` with a `reason` of 2.13.
- A value that makes the file not valid, for example a value with a template marker, gives `422 invalid_file` with `errors`.
- A result above a limit of 5.15 gives `422 limit_exceeded`.
- With `storage.read_only = true`, the route gives `403 read_only_store` (2.32, 3.13). It changes nothing.

### 5.17 Create files

`POST /api/files` creates files. The body is `{"files": [{"path": "<path>", "text": "<text>"}]}`. It has 1 file or more, up to the fixed cap of 7.10. The request creates all the files or none.

The answer is `201 {"created": [{"path": "<path>", "etag": "<etag>", "refused": <boolean>}]}`, in the order of the request. `etag` and `refused` are as in 5.15.

- With `storage.read_only = true`, the route gives `403 read_only_store` (2.32, 3.13). It changes nothing.
- A path that exists gives `409 already_exists`. Pupitre creates no file.
- A text or a path that is not valid (2.14), or a path that comes two times in the request, gives `422 invalid_file` with `errors`.
- More than 256 files give `422 limit_exceeded` with the `limit` `files in one create request` (7.10). The server counts the files before it reads a path. A count above a limit of 5.15 gives the same code.
- A path in an excluded folder gives `404 not_found` (2.2). Pupitre creates no file.
- The New menu (12.15) uses this route for the vars file of a host, a playbook, an inventory and an upload.

### 5.18 The rules

`GET /api/rules` gives the data of the Rules page (12.18).

```json
{"rules": [{"id": "A1", "name": "...", "why": "...", "change": "...", "files": ["roles/web/tasks/legacy.yml"]}],
 "modules": [], "lookups": [], "forbidden_keywords": [], "refused_variables": [],
 "pupitre_variables": [],
 "layout": {"entries": [{"path": "ansible.cfg", "meaning": "The settings of the folder."}]}}
```

Part 9 owns the content of each member (9.14). `files` of a rule lists the paths of the files that have a problem of that rule.

- `modules` and `lookups` are lists of text: the names of `playbooks.modules` and `playbooks.lookups` (6.13), in the order of the configuration.
- An item of `forbidden_keywords` is `{keyword, rule, why}`. An item of `refused_variables` is `{name, why}`.
- An item of `pupitre_variables` is `{name, type, meaning, read}`: the columns of the table of 9.10.
- `layout` is `{entries}`. An item of `entries` is `{path, meaning}`. The paths use the folders of 6.10.

### 5.19 Runs

`GET /api/runs?inventory=&playbook=&limit=&after=` lists the runs of a pair, newest first. `inventory` and `playbook` are necessary. The order is by `created_at`, then by `id`, both from the newest. The list rules are in 5.6.

```json
{
  "items": [{"id": "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42", "mode": "apply", "inventory": "production", "playbook": "playbooks/site.yml",
             "status": "passed", "created_at": "2026-12-09T09:10:00.000Z",
             "started_at": "2026-12-09T09:10:01.000Z", "finished_at": "2026-12-09T09:12:00.000Z",
             "hosts": [{"host": "web-01", "state": "changed"}]}],
  "next": "<cursor>",
  "now": "2026-12-09T10:00:00.000Z"
}
```

- An item has `id`, `mode`, `inventory`, `playbook`, `status`, `created_at` and `hosts`. It has the optional members `reason`, `started_at` and `finished_at`.
- `status` is a status of 4.36. `reason` is a reason of 4.28. It is absent when the run has no reason.
- `hosts` lists each host of the run with its state (4.27), in the order of the run record.
- `now` is the time of the server.

`GET /api/runs/{r}` gives the run record. The members are those of 4.35. The answer also has `counts`: a list with one item for each host, in the order of `hosts` of the record.

```json
{"host": "web-01", "state": "changed",
 "counts": {"ok": 9, "changed": 4, "unreachable": 0, "failed": 0, "skipped": 0, "rescued": 0, "ignored": 0}}
```

Before the event `stats`, the counts of a host come from its events `host_result`. `ok` counts the results `ok` and `changed`, and each other status counts in its own member. `rescued` and `ignored` are then 0. With the event `stats`, the counts are those of `stats`.

The member `kex` of the record gives the key exchange method of each SSH host that the broker reached (4.22, 4.35), for example `{"web-01": "mlkem768x25519-sha256", "db-01": "curve25519-sha256"}`.

While a live run has a page key, the answer also has `relay`: `{"state": "attached"}` or `{"state": "detached", "stop_at": "<time>"}`. `stop_at` is the time of the last poll, plus 40 s, plus `runner.signer_lost_grace` (4.24).

The record has no secret, no vault password and no private key (4.35).

### 5.20 Events and output of a run

`GET /api/runs/{r}/events?after=<seq>&limit=<n>` gives the event lines with a `seq` above `after`. `after` is an integer from 0. Absent, it is 0. `limit` is from 1 to `server.max_page_items`. Absent, it is `server.max_page_items`.

The answer is `{"items": [...], "last_seq": <n>, "complete": <boolean>, "truncated": <boolean>}`.

- Each item is a stored event line as JSON. Its members are those of 4.27.
- `last_seq` is the highest `seq` of the page. It equals `after` when no line comes.
- `complete` is `true` when the run is final and the page has fewer than `limit` lines.
- `truncated` is `true` when the run has the mark `events_truncated` (4.35).

`GET /api/runs/{r}/output?offset=<n>&limit=<bytes>` gives the bytes of the output from `offset`. `offset` is an integer from 0. Absent, it is 0. `limit` is from 1 to 1,048,576. Absent, it is 1,048,576. An `offset` above the stored length gives an empty body.

The answer has `Content-Type: application/octet-stream` and these headers:

| Header | Value |
|---|---|
| `X-Pupitre-Output-Length` | The current length of the stored output |
| `X-Pupitre-Run-Complete` | `true` when the run is final, else `false` |
| `X-Pupitre-Output-Truncated` | `true` when the run has the mark `output_truncated` (4.35), else `false` |

The page asks again each second while the run is not complete (12.10). The server holds no request open. A run of another node has its events and output in the store (4.32).

### 5.21 Start a run

`POST /api/runs` starts a run. The body has these members:

| Member | Type | Meaning |
|---|---|---|
| `inventory` | text | The name of the inventory |
| `playbook` | text | The path of the playbook |
| `mode` | text | `check` or `apply` |
| `hosts` | list of text | The selected hosts, in order |
| `vars` | list of `{name, value}` | The values of the Run variables, in order (10.12) |
| `key` | object, optional | `{type, public_key, place}`: the public part of the page key (11.1) |
| `channel_hash` | text, optional | The SHA-256 of the channel, as 64 lower-case hexadecimal characters (4.24) |
| `sealed` | object, optional | `{key_id, epk, nonce, ciphertext}`: the sealed inputs (11.11) |

- `key` and `channel_hash` are absent when no selected host uses SSH (10.16). Else they are necessary.
- `key.type` is one of the values of `runner.key_types` (6.12). `key.public_key` is the type and the base64 key of OpenSSH, with one space and no comment. `key.place` is `page`, `this browser` or `server` (11.6). The request has no `fingerprint`. The server computes it from `public_key` in the form of 11.4, and writes it in the run record (4.35).
- `sealed` is necessary when the pair needs a vault password (10.18). Else it is absent. 11.11 owns the format and 4.9 owns the use. The member `key_id` has the form of 4.7.
- `epk`, `nonce` and `ciphertext` are base64 text with padding (RFC 4648). They give 32 bytes, 12 bytes, and 16 to 8148 bytes. Another value gives `422 invalid_run_request`.
- The request holds no private key, no passphrase and no vault password in clear text.
- The body has the cap `server.max_request_bytes` (7.10).
- The count of `vars` has the bound `limits.max_run_vars`. Each value has the bound `limits.max_run_value_bytes`. All values have the bound `limits.max_run_vars_bytes` (6.14). Above a bound, the answer is `422 limit_exceeded`.
- A request that is not valid gives `422 invalid_run_request` with `errors`. The checks of the public key are the type and the size of 5.25. 4.4 owns the other checks.

The server checks the request in the order of 4.4. The errors that it gives are: `invalid_run_request`, `limit_exceeded`, `ceiling_exceeded`, `apply_disabled`, `plan_failed`, `file_refused`, `seal_key_changed`, `host_busy`, `runner_busy` and `runner_unavailable`.

The answer is `201` with the header `Location: runs/<id>`. The value is a relative reference. A client resolves it against the URL of the request (RFC 9110 section 10.2.2). The request `POST https://pupitre.example.test/pupitre/api/runs` gives `https://pupitre.example.test/pupitre/api/runs/<id>`. The body is this:

```json
{"id": "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42", "users": [{"host": "web-01", "user": "deploy"}], "hosts": ["web-01"],
 "max_signatures": 8, "command": "ansible-playbook ..."}
```

- `id` is the run id.
- `users` gives the SSH user of each SSH host (4.13).
- `hosts` is the list of hosts that the run uses, in order.
- `max_signatures` is the most signatures that the run can ask from the page (4.24). It is the number of SSH hosts times `limits.max_signatures_per_host`.
- `command` is the display form of the command (4.16).

The page compares `users` and `hosts` with what it showed to the user (11.9).

### 5.22 The signer route

`POST /api/runs/{r}/signer` is the long poll of the page relay (4.24). The body has these members:

| Member | Type | Meaning |
|---|---|---|
| `channel` | text | The channel of the page, 32 bytes as base64 |
| `after` | integer | The page asks for the requests with `n` above this value |
| `replies` | list | Zero or more replies: `{n, signature}` or `{n, refused}` |

- `signature` is the SSH signature blob of the sign request `n`, as base64 (11.9). `refused` is a page refusal code of 11.9.
- A reply for an `n` that has a reply already has no effect. A reply for an `n` that the runner never made gives `400 bad_request`.
- `requests` has at most 200 items. A body with more than 200 `replies` gives `400 bad_request`.
- The route asks only the question `access` (3.20). Then the server decodes `channel` and compares the SHA-256 of its 32 bytes with the member `channel_hash` of the run record (4.35), in constant time. A `channel` that is not base64 of 32 bytes gives `400 bad_request`. A different hash gives `403 wrong_channel`.

The server holds the request until one of three events. An open sign request has `n` above `after`. The state is `done`. The long poll time of 7.10 ends. A request is open until it has a reply.

The answer is `200 {"state": "attached", "requests": [...]}` or `200 {"state": "done", "requests": []}`.

```json
{"state": "attached",
 "requests": [{"n": 7, "host": "web-01", "user": "deploy", "algorithm": "ssh-ed25519", "data": "<base64>"}]}
```

- `state` is `attached` or `done` (4.24). `done` means that the run has ended.
- A request has `n`, `host`, `user`, `algorithm` and `data`. `data` is the data to sign, as base64 (11.9). `algorithm` is the signature algorithm (11.9).
- A long poll that ends with no open request gives `state` `attached` and an empty `requests`.

Each run has one poll at a time. A second poll with the same channel ends the first poll on the same instance with `200` and no request. A poll with a wrong channel never ends another poll.

A reply for a run that has ended gives `409 run_finished`. A poll for a run that has ended, with no reply, gives `200` with the state `done`. A body above the cap of 7.10 gives `413 payload_too_large`. 4.24 owns the behaviour of the relay.

### 5.23 Stop a run

`POST /api/runs/{r}/cancel` stops a run. It has no body and no channel. It needs the action of the run mode on the pair of the run (3.10). 4.29 owns the stop.

- The answer is `200` with the run record (5.19).
- A run that has ended gives `409 run_finished`.
- A run that already has a stop request gives `200` with the record unchanged.
- When another write changes the status at the same time, the server reads the run again 3 times at most. Then it gives `409 conflict`.

### 5.24 The seal key

`GET /api/seal-key` gives the seal key of the runner node. It asks only the question `access` (3.20).

```json
{"key_id": "<id>", "public_key": "<base64>", "algorithm": "x25519-hkdf-sha256-aes256gcm"}
```

- `key_id` is the id of the seal key (11.11).
- `public_key` is the X25519 public key, 32 bytes as base64 text with padding.
- `algorithm` is the fixed text of the seal format (11.11).

The route gives `503 runner_unavailable` (4.7) in three cases. No runner node holds the lease, or the runner is off. Or the seal key of the lease has a wrong MAC (2.21). A run request with another `key_id` gives `409 seal_key_changed` (4.9). Then the page gets the key again and seals again.

### 5.25 Stored keys

The server holds the stored keys that the page keeps in the place `server (encrypted)` (11.6). A stored key is one blob that the page made (11.5). The server never reads its content. The routes of this section exist only with `runner.server_key_store = true` (6.12). Else they give `404 not_found` with no question (5.3).

`GET /api/keys` gives `{"items": [...]}`. An item has these members. It has no blob.

| Member | Meaning |
|---|---|
| `name` | The name of the key (2.1) |
| `type` | One of the values of `runner.key_types` (6.12) |
| `fingerprint` | The SHA-256 fingerprint of the public key, in the form `SHA256:` of 11.4 |
| `public_key` | The public key in the form of `key.public_key` (5.21) |
| `created_at` | The time of the creation |
| `size` | The size of the blob in bytes |

- `GET /api/keys/{name}` gives the same members and the member `blob`, as base64.
- `PUT /api/keys/{name}` stores a key. The body is `{"type", "public_key", "fingerprint", "blob"}`. The request has `If-None-Match: *` (5.5). The answer is `201` with the item. The blob is base64 text.
- `DELETE /api/keys/{name}` deletes a key. The answer is `200 {}`. A key that does not exist gives `404 not_found`.

The errors of `PUT` are these:

- `409 already_exists` when the name is in use.
- `422 limit_exceeded` with `limits.max_stored_keys`, when the server holds that count of keys.
- `422 invalid_key` with `errors`, when a check below fails.

The server checks the size of the blob and the form of the blob header (11.5): the magic, the version and the floors. It also checks that the name and the fingerprint of the header equal `name` and `fingerprint`. It never reads the content of the blob.

The server also checks the public key. Its `type` MUST be in `runner.key_types`. For `rsa`, its size MUST NOT be below `runner.key_rsa_min_bits` (6.12). `fingerprint` MUST be the fingerprint of the public key. A failure gives `422 invalid_key`.

A key older than `runner.stored_key_max_age` is not in the list. The server deletes it (2.24). `POST /api/runs` makes the same check of the type and the size on the public key of the run. A failure gives `422 invalid_run_request`.

The row of a stored key keeps the time of the server as `created_at`. The age rule of 2.24 uses this time.

The mode `authzen` asks `key.read` or `key.write` on the service node (3.9). The mode `open` asks nothing (3.22).

### 5.26 The ProcurAuth routes

| Route | Rule |
|---|---|
| `GET /.well-known/procurauth/actions` | 3.12 |
| `GET /.well-known/procurauth/resources` | 3.16 |

`HEAD` works for both routes. They are at the root, with no prefix. When a proxy publishes Pupitre under a prefix, the edge maps the path `/.well-known/procurauth/` of the origin to the same path of Pupitre (5.2). The origin has one action document, also when two prefixes lead to the same Pupitre. In the mode `open`, both give `404 not_found`.

### 5.27 The ops listener

| Route | Answer |
|---|---|
| `GET /livez` | `200` with the body `ok`, while the process serves |
| `GET /readyz` | `200` with `ok` when each check below holds, else `503` with the name of the first check that fails as the body |
| `GET /metrics` | The metrics of 6.31 in the Prometheus text format 0.0.4 |

The checks of `/readyz` are three. The store is open and answers (`store`). The model of the volume is within the limits of 2.30 (`volume`). When `runner.execute = true`, the runner loop has started (`runner_lease`). A PDP outage never changes `/readyz`.

The check `store` is the result of the last poll of the store. The flag of `runner_lease` is `true` after the start of the runner loop (4.7). It never changes later.

### 5.28 Static files

The shell of the page is one HTML file with a `<base href>`. The server computes the value from the path of the request: `./` for the path `/`, and `../` for each more level. The page thus loads each file relative to the document.

The shell holds no data and no absolute URL of the service. The page loads its data from the API after the session answers (12.1). The server gives the shell for `GET` and `HEAD` of the path `/`. No other path gives the shell.

The static files are below `/static/<build>/`. `<build>` is the first 12 hexadecimal characters of a SHA-256 over all static files. The server computes it at start. The hash reads the files in the order of their paths. For each file it reads the path, a zero byte, the bytes and a zero byte. A path with another build id gives `404 not_found`.

| Answer | `Cache-Control` |
|---|---|
| Each answer of `/api/`, the two ProcurAuth routes, and each error | `no-store` |
| The shell of the page | `no-cache` |
| A file below `/static/<build>/` | `private, max-age=31536000, immutable` |

The static files include the modules of the page, the key worker and the vendored Argon2id file (11.15). The binary serves all of them. Pupitre never serves a file from a CDN, and the page makes no request to another origin.
