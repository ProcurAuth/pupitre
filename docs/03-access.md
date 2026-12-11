# Pupitre specification, part 3: access

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 3. Access

### 3.1 Principle

Pupitre is a PEP of the ProcurAuth protocol, version 1.1, in the mode `authzen`. It uses the crates `procurauth-pep` and `procurauth-core` of the repository `ProcurAuth/procurauth`, at one full commit (8.9). Where the library does not cover a rule of the protocol, the code of Pupitre does it, and this part gives the rule.

ProcurAuth is optional. The mode `open` asks no question. The block `access` is mandatory, and its key `mode` has no default (6.11). So no instance gets the mode `open` by error.

Pupitre keeps no user list (1.2). No run record (4.35) and no version of a file (2.15) holds a subject. Only the log line `access.decision` (6.30) keeps the subject, as the audit of the PDP.

### 3.2 The two modes

| | `open` | `authzen` |
|---|---|---|
| Token | None. The subject is `-`. | An identity token on each request, in the header `access.identity.header` (3.4). |
| Who guards the page | The reverse proxy | The edge and the PDP |
| Questions | None | One or more for each request (3.10, 3.13) |
| `run.apply`, and `run.check` for a Check that holds hosts | Refused with `403 apply_disabled`, unless `runner.allow_apply_in_open_mode = true` (3.22) | Decided by the PDP |
| `file.write` | Permitted for each request, unless `storage.read_only = true` (3.22) | Decided by the PDP, unless `storage.read_only = true` (3.3) |
| Action document and options route | `404 not_found` | Served (3.12, 3.16) |
| Start | The log line `access.mode_open` at each start, at the level `warn` | The PDP link needs TLS, or `access.pdp.plain_http = true` with a warning at start |

### 3.3 What each mode serves

The mode never changes the routes of part 5, except the two ProcurAuth routes. A feature that the configuration turns off is absent: its routes give `404 not_found`, and the action document does not list its actions (P 5.2a).

| Configuration | Published actions | Effect on the routes |
|---|---|---|
| `runner.enabled = true`, `runner.server_key_store = true` | The six actions of 3.9 | All routes |
| `runner.enabled = true`, `runner.server_key_store = false` | `file.read`, `file.write`, `run.check`, `run.apply` | The routes of 5.25 give `404 not_found` with no question. |
| `runner.enabled = false` | `file.read`, `file.write` | The routes of 5.19 to 5.25 give `404 not_found` with no question. |

The actions `run.check` and `run.apply` exist only with `runner.enabled = true` (6.12). The actions `key.read` and `key.write` exist only with `runner.enabled = true` and `runner.server_key_store = true`. A stored key serves only a run.

The read-only store is not a feature that is off. The three write routes of files stay, step 4 of 3.13 lets them pass, and step 8 refuses them with `403 read_only_store`.

The action `file.write` exists only with `storage.read_only = false` (2.32). With `true`, no row of the table lists it, and each other action stays as the table says. So the document lists `file.read` only with `runner.enabled = false`, and five actions at most.

### 3.4 The identity token

The block `access.identity` gives the values of P 9.4 (6.11). They are the token header, the issuer, the service id, the public keys, the maximum age and the clock skew. The checks are the checks of P 9.4:

- The algorithm is `Ed25519` or `ES256`. The header `typ` is `JWT`.
- `iss` equals `access.identity.issuer`. `aud` is `access.identity.audience`, or an array that holds it.
- `iat`, `exp` and `nbf` are JSON integers with digits only (P 9.3). `exp` minus `iat` is not above `access.identity.max_age`.
- The skew `access.identity.clock_skew` applies to `iat`, `exp` and `nbf`.
- With one public key, the token can have no `kid`. With more than one public key, the token MUST have a `kid` of the set.
- A JWK Set with more than one key MUST give a different `kid` to each key. Else the start stops (6.15).
- Pupitre gives each key of a PEM text the RFC 7638 thumbprint as its `kid`. A token for a PEM key names it in `kid`, or has no `kid` when the text holds one key.
- The `sub` of the token MUST NOT be `-`. This is the subject of the mode `open` in the log line `access.decision` (3.22). Such a token gives `401 unauthenticated`.
- The service reads the token only from the configured header, never from `Authorization`, a cookie or a query parameter. Two copies of the header give `401 unauthenticated`.

Pupitre sends only `sub` to the PDP (P 9.6). It never uses `owner` in a decision (P 9.5). It writes `owner` in the log line `access.decision` when the token has it.

### 3.5 The link to the PDP

The block `access.pdp` gives the URL, the credential, the CA file, `plain_http`, the timeout, the cache time and the pool size (6.11).

- The link uses TLS with the CA file of `access.pdp.ca_file`. A URL with the scheme `http` needs `access.pdp.plain_http = true`. Pupitre then writes the warning `access.pdp_plain_http` at start.
- The credential goes in `Authorization: Bearer` (P 10.0, step 4). It is a secret of the configuration.
- At most `access.pdp.max_connections` requests go to the PDP at one time. A request that waits longer than `access.pdp.timeout` for a place fails with `503 pdp_unavailable`.
- Pupitre reads the metadata of the PDP (`/.well-known/authzen-configuration`) at the first question. It checks the bounds that the PDP publishes as local bounds (P 10.7a).

### 3.6 The service id

The service id is `access.identity.audience`. It is the member `server` of the action document (P 5.2), and the id of the resource of type `service`. It follows P 4.1: 1 to 256 bytes of UTF-8 with no control character.

### 3.7 The resource tree

```text
service                      access.identity.audience
└── volume                   the id of the volume              depth 1
    └── inventory            the name of an inventory          depth 2
        └── playbook         the path of a playbook            depth 3
```

An instance serves one volume (2.2), so the tree has one node of type `volume`. The tree uses 3 of the 4 levels that P 4.1 permits. The resource types are `service`, `volume`, `inventory` and `playbook`.

The id of a node is the service id (3.6), the volume id, the inventory name or the playbook path, as 2.1 gives them. Each id follows P 4.1.

A playbook node is always below an inventory: the same playbook under two inventories is two nodes. This node is a pair (1.6). A grant on a node covers each node below it, also a pair that a person adds later (P 4.3). So a grant of `run.apply` on `inventory:production` covers each pair of `production`.

The tree has no host node. The ceiling `max_hosts` bounds the hosts of a run (3.11).

### 3.8 The chain and the node path

Pupitre sends the node and the chain of its ancestors in `resource.properties.ancestors` (P 4.1). The chain starts at the service and ends at the parent of the node. Example, the playbook `playbooks/site.yml` of the inventory `production` of the volume `main`, for the service `pupitre`:

```json
{ "type": "playbook", "id": "playbooks/site.yml",
  "properties": { "ancestors": [ { "type": "service", "id": "pupitre" },
                                 { "type": "volume", "id": "main" },
                                 { "type": "inventory", "id": "production" } ] } }
```

The node path is the path form of P 5.2, without the service: `volume:main/inventory:production/playbook:playbooks%2Fsite.yml`. The ids of the volume and of the inventory hold only letters, digits, `.`, `_` and `-` (2.1), so they need no escape.

In the last segment of a node path, Pupitre writes some bytes as `%XX` with upper-case hexadecimal digits. These are the bytes that are not an ASCII letter, a digit, `.`, `_` or `-`. So a `/` of a playbook path is `%2F`. The logs use the node path.

The chain comes from the server, never from a value of the request (P 4.5). A run request (4.3) names an inventory and a playbook. The server finds them in the volume and builds the chain from the volume.

### 3.9 The actions

The table gives the six actions. A request never needs another action. 3.3 tells which of them exist, with the effect of `storage.read_only`.

| Action | Node | Meaning |
|---|---|---|
| `file.read` | volume or inventory (3.10) | Read the tree, the pair views, the files, the plans, the host variables, the Ansible options and the Rules page. Read the runs of an inventory, with their events and output. |
| `file.write` | volume or inventory (3.10) | Write a whole file, edit one value of a file and create files. Absent with `storage.read_only = true`. |
| `run.check` | pair (playbook under inventory) | Start a Check of a pair. Stop a Check. |
| `run.apply` | pair | Start an Apply of a pair. Stop an Apply. |
| `key.read` | service | List the keys that the server stores. Read one stored blob. |
| `key.write` | service | Store a key on the server. Delete a stored key. |

The action document gives, for each action, the types of its node and the types above it. So `file.read` and `file.write` list `service`, `volume` and `inventory`. `run.check` and `run.apply` list `service`, `volume`, `inventory` and `playbook`. `key.read` and `key.write` list `service`.

No action gives a vault password, a passphrase or a private key, because the server never holds them in clear.

A playbook file runs as code on the hosts and on the runner node (controller plays run in the sandbox). So `file.write` on the volume node is as strong as `run.apply` for an attacker. Grant it with care (7.15).

A Check that has a task with `check_mode: false` can change a host (4.5). Grant `run.check` on such a playbook with the same care as `run.apply`.

Pupitre has no MCP endpoint. The action document publishes these actions with their names and their types, so a later MCP binding of the protocol can use the same names.

### 3.10 The node of a request

Each request asks its question on the node that these rules give.

- A file under `<inventories_dir>/<inventory>/` maps to the node of that inventory, when `<inventory>` follows the rule of an inventory name (2.1). `<inventories_dir>` is the key `storage.volume.inventories_dir` (6.10). Each other file maps to the volume node. Examples are a file directly in `<inventories_dir>` and a file in a folder whose name is not an inventory name. The actions are `file.read` and `file.write`.
- The name in the path makes the inventory node, also when the folder does not exist. So `file.write` on the volume node lets a person create an inventory.
- A pair view, a plan, the host variables and the Ansible options (5.10 to 5.13) read files of the playbook and of the inventory. They ask `file.read` on the volume node and on the inventory node.
- The Rules page (5.18) asks `file.read` on the volume node.
- The tree (5.9) asks the display questions of 3.15.
- The run reads (5.19, 5.20) ask `file.read` on the inventory node of the run. They are the list of runs, the run record, and the events and output of a run.
- A run request asks `run.check` or `run.apply` on the pair node of the request, as its mode says (5.21).
- `Stop` asks the action of the run mode on the pair node of the run (5.23).
- The stored keys (5.25) ask `key.read` or `key.write` on the service node.

A run record names its inventory and its playbook (4.35). So the node of a run exists as long as the record exists.

A request can name files of more than one node. An example is a request that creates files of two inventories. Pupitre asks one question for each node, and each answer MUST be `true`. The files of the request (7.10) bound the questions.

The signer route asks no question about a node. It asks only the question `access`, and the channel of the run is its check (3.20).

### 3.11 The ceiling `max_hosts`

`max_hosts` is the most hosts of one run. The action document declares it with `min` 1 and `max` equal to `runner.max_hosts` (6.12). It applies to `run.check` and `run.apply`.

- The ceiling of a use is `context.limits.max_hosts` of the answer to the use, when the answer has it (P 7.3, P 8.1). The `max` of the declared limit is `runner.max_hosts`.
- The count is the length of `hosts` of the run request (4.3).
- A count above the ceiling of the answer gives `403 ceiling_exceeded`, with the members `ceiling` and `limit` (5.4). A count above `runner.max_hosts` gives `422 limit_exceeded` (4.4). Pupitre never runs a part of the hosts.

### 3.12 The action document

`GET` and `HEAD /.well-known/procurauth/actions` give the action document (P 5.1). The route needs no token and asks nothing. Pupitre builds the document one time at start with a function of the library. It serves the same bytes at each read, with `Content-Type: application/json` and `Cache-Control: no-store`. In the mode `open`, the route gives `404 not_found`.

The document for `audience = "pupitre"`, `runner.enabled = true`, `runner.server_key_store = true` and `runner.max_hosts = 100`:

```json
{
  "server": "pupitre",
  "resource_types": [
    { "name": "volume", "parent": "service",
      "description": "The Ansible folder that the instance serves." },
    { "name": "inventory", "parent": "volume",
      "description": "One inventory of the volume." },
    { "name": "playbook", "parent": "inventory",
      "description": "One playbook, run against one inventory." }
  ],
  "actions": [
    { "name": "file.read", "resource_types": ["service", "volume", "inventory"],
      "description": "Read the files, the plans, the options and the runs. Never a secret value." },
    { "name": "file.write", "resource_types": ["service", "volume", "inventory"],
      "description": "Write, edit and create files." },
    { "name": "run.check", "resource_types": ["service", "volume", "inventory", "playbook"],
      "description": "Start a Check of a pair. Stop a Check.", "limits": ["max_hosts"] },
    { "name": "run.apply", "resource_types": ["service", "volume", "inventory", "playbook"],
      "description": "Start an Apply of a pair. Stop an Apply.", "limits": ["max_hosts"] },
    { "name": "key.read", "resource_types": ["service"],
      "description": "List the stored keys of the server. Read one encrypted blob." },
    { "name": "key.write", "resource_types": ["service"],
      "description": "Store a key on the server. Delete a stored key." }
  ],
  "limits": [
    { "name": "max_hosts", "label": "Most hosts of one run",
      "description": "The most hosts that one run can reach.",
      "unit": "hosts", "kind": "ceiling", "min": 1, "max": 100 }
  ]
}
```

Rules:

- `server` is `access.identity.audience`.
- The three types never change. The document has no member `resources`: the inventories and the playbooks change while Pupitre runs, so the options route gives them (3.16).
- The document lists the actions that 3.3 publishes. With `runner.enabled = false`, it lists only `file.read` and `file.write`, and it has no member `limits` (P 5.2a). With `runner.server_key_store = false`, it has no `key.read` and no `key.write`. With `storage.read_only = true`, it has no `file.write`.
- The document has no member `approval` (P 5.2b).
- The document is less than 8 KiB, with 6 actions at most, 3 types and 1 limit, within P 5.3c. With `storage.read_only = true`, it has 5 actions at most.

### 3.13 The order of the checks

Each request on the main listener passes these steps in this order. A step that refuses stops the request.

1. Limits of the request line, the headers and the declared body size (7.10), then the check of the header `Host` (7.4). Refusal: 400, 404, 405, 413, 414, 421 or 431.
2. The write guard on each `POST`, `PUT`, `PATCH` and `DELETE` (7.4). Refusal: `403 cross_site_request` or `415 unsupported_media_type`.
3. The token check, in the mode `authzen`, on each route except the action document (3.4). Refusal: `401 unauthenticated`.
4. A feature that is off (3.3). Refusal: `404 not_found`, with no question.
5. The body read, within its limit (7.10). Refusal: 408 or 413.
6. The shape of the request: the parameters, the JSON syntax of 2.10 and the closed members of the body. Refusal: `400 bad_request`. For `POST /api/runs`, this step checks the JSON syntax only. The server checks the members after step 8 (4.4 step 1, `422 invalid_run_request`).
7. The lookup of the node of the request (3.10). An unknown item follows 3.14.
8. The decision of the use, for each node of the request. Refusal: 403 or 503. On a route that writes a file (5.7) with `storage.read_only = true`, the decision has one more rule (below).
9. The plan of the pair, for `POST /api/runs`, then the process rule: `403 apply_disabled` (3.22). The rule needs the plan, because a Check that holds hosts is refused too (4.5). Refusal: `422 plan_failed`, `422 limit_exceeded` or `403 apply_disabled`.
10. The validation of the file or of the run request, and the rules across files (2.12 to 2.14, 4.4). The ceiling check is step 4 of 4.4 (3.11). Refusal: 403, 409 or 422.
11. The effect: the write of the file or the run record.

**The rule of the read-only store.** The action `file.write` does not exist with `storage.read_only = true` (3.3). So a write route of a file (`PUT`, `PATCH` and `POST` of `/api/files`) never asks it. Step 8 then goes as follows:

- In the mode `open`, it asks no question. It gives `403 read_only_store` at once.
- In the mode `authzen`, it asks `file.read` on each node of the request (3.10), with the match `node` and with no kept answer (3.17). A `false` answer gives the `403 forbidden` of the route, byte for byte: its member `action` is `file.write` (3.14 item 4, 3.21). When each answer is `true`, the route gives `403 read_only_store`. A failure gives `503 pdp_unavailable`.

So a person who cannot read the node gets the refusal of a person who cannot write. That person learns nothing about the node or its files. The value of `storage.read_only` is not a secret: the action document and the session show it. Steps 9 and 10 and the effect never run.

A request runs in its own task. A client that closes the connection does not stop the request. The write and the log line stay complete (7.10).

So a subject without the right never reaches the validation of a file, and never learns a rule of a value.

### 3.14 Unknown and forbidden give the same answer

An inventory, a playbook or a run that does not exist MUST give no information to a subject without the right to see it. In the mode `authzen`:

1. A read route or `Stop` names an inventory, a playbook or a run that the volume or the store does not hold. Pupitre asks the action of the route on S, with the match `node`. A `false` answer gives `403 forbidden`. A `true` answer gives `404 not_found`. A failure gives `503 pdp_unavailable`.
2. Pupitre asks this question at each request. It never uses a kept answer for it, and it keeps no answer to it (3.17).
3. Before the decision, Pupitre does the same work for an item that exists and for one that does not exist. This work is the body read and the shape check. It reads no file text before the decision. It reads the list of inventories and playbooks, and the record of a run, in both cases.
4. The `403` of rule 1 is the `403` of each other refusal of the route. It has the same status, the same headers and the same body. Its member `action` is the action of the route.
5. A file that does not exist under a node that exists gives `404 not_found`, after a `true` answer on the node of its path.

A write asks its question on the node of its path (3.10), because a write can create the item. A Stop of a run that does not exist asks `run.check` on the service.

In the mode `open`, an unknown item gives `404 not_found`.

### 3.15 The display filter

A list shows only the items that the subject can see. The tree (5.9) and the options route (3.16) are lists. A `true` answer for the display never lets an operation run (P 4.4).

- **The tree.** The volume is listed when `file.read` with the match `subtree` is `true` on the volume node. An inventory is listed when `file.read` with the match `subtree` is `true` on its node. The playbooks are listed when `file.read` with the match `node` is `true` on the volume node, the node of their files (3.10).
- **The Volume view data.** The tree gives the data of the Volume view (12.17) only when `file.read` with the match `node` is `true` on the volume node. Else the volume has only its id.
- **The options route.** For each item, Pupitre asks the published actions whose `resource_types` hold the type of the item. It asks with the match `subtree` and stops at the first `true` answer (3.16).
- **The budget.** The questions of one request are at most `access.options_max_questions` (6.11). The tree asks at most two questions plus one for each inventory.
- **The minimum of the budget.** The key MUST NOT be below the larger of two numbers (6.16). The first is the most questions of one item of the options route plus the questions of its parent. The second is two plus `limits.max_inventories` (6.14). The check C9 of 6.16 checks both numbers. The first number counts the published actions, so `storage.read_only = true` makes it smaller by one for an item of the type `volume` or `inventory`.
- A failure of the PDP gives `503 pdp_unavailable`, never a list that the failure made shorter.
- Example: a subject has `file.read` on the inventory `staging` only. The tree shows the volume with its id, and `staging`. It shows no playbook and no Volume view data.

### 3.16 The options route

`GET /.well-known/procurauth/resources` lists the children of a node, page by page (P 5.6 to P 5.8). It needs a valid token. It has no action of its own. In the mode `open`, it gives `404 not_found`.

| `type` | `parent` | Children | `label` | `has_children` |
|---|---|---|---|---|
| `volume` | absent | The volume of the instance | The volume id | `true` |
| `inventory` | `volume:<v>` | The inventories of the volume | The inventory name | `true` |
| `playbook` | `volume:<v>/inventory:<i>` | The playbooks of the volume | The playbook path | `false` |

- For each child, Pupitre asks the published actions whose `resource_types` hold the type of the child, with the match `subtree`, in the order of 3.9. It stops at the first `true` answer. A child with a `true` answer is in the list (P 5.6).
- The search `q` keeps the visible children whose id or label holds the text, with no case for ASCII letters. `q` has 256 bytes at most. Pupitre asks the display questions for the children first and applies `q` to the visible ones. So the questions never depend on `q`, and a search cannot show that a hidden name holds the text.
- `limit` is an integer from 1 to `access.options_page_items`. Absent, it is `access.options_page_items`. A value above the bound gives `400 invalid_options_request`. Pupitre never changes the value.
- The budget has the minimum of 3.15: a smaller budget could never end one item after the question on its parent (6.16).
- The items are in the byte order of the id. The route walks the children and fills the page up to `limit` visible items that the search keeps. A search that keeps few items can give a page with no item and a `next` value. One request asks at most `access.options_max_questions` questions. When the bound stops the walk, the answer holds the items that it found and a `next` value. The answer can have no item and a `next` value.
- The parameter `after` holds the cursor of the previous answer (P 5.7). The cursor is the base64url text, with no padding, of a body and a tag. The body is `<type>` U+000A `<parent>` U+000A `<last shown id>` U+000A `<count of skipped children after it>`. The skipped children are the children that the walk examined and did not show. The cursor has 2,048 bytes at most. It never holds the id of a child that the subject cannot see.
- The tag is the HMAC-SHA256 of the route `options`, the subject and the body, with the cursor key (2.27), as 5.6 tells. So only Pupitre makes a cursor, and a cursor of one subject is not a cursor of another subject.
- A cursor with no id and a count is the cursor of a page with no shown item. A cursor that this route did not make for the same subject, `type` and `parent` gives `400 invalid_options_request`. A cursor with a changed id or count gives the same error. So a caller cannot count the hidden children above an id of its choice.
- The query string follows P 5.7: Pupitre decodes each `%XX` one time. A raw `+`, a lower-case percent escape such as `%3a`, and an escape that is not valid give `400 invalid_options_request`. A parameter two times, a request with no `type`, or a `type` that is not the type of the children of `parent` gives `400 invalid_options_request`. An unknown parameter has no effect.
- Pupitre gives each label whole. P 5.8 asks a caller to accept 60 characters, so a caller MAY treat a longer label as a failed call. So keep a volume id, an inventory name and a playbook path to 60 characters or less.
- A parent that does not exist gives an answer with no item and no `next` (P 5.7). A PDP failure gives `503 pdp_unavailable`, never an empty list.
- Before the walk, the route asks the display questions of 3.15 on the parent, with the match `subtree`, inside the budget. A `false` answer gives the answer of a parent that does not exist. So the answer never tells that a hidden parent exists, or how many children it has.

### 3.17 The answer cache

The library keeps the answers of the PDP for `access.pdp.cache_ttl` at most (P 10.1).

- The key is the subject, the action, the resource with its chain, and the match.
- The cache holds `access.pdp.cache_entries` entries at most. When it is full, it keeps no new answer (P 10.1b).
- A failure is never kept. `cache_ttl = "0s"` keeps no answer.
- Pupitre keeps the answer to the question `access` (3.20) itself, for the same time and with the same bound. The key is the subject. Only a `true` answer is kept: Pupitre never keeps a `false` answer.
- The questions of a `POST`, `PUT`, `PATCH` or `DELETE` route never use a kept answer, and the cache keeps no answer to them. The exception is the question `access` of the signer route, which a page polls often. So a revoked grant stops each write and each run at once.
- The question of 3.14 never uses a kept answer.
- Each instance has its own cache. With several instances (the profile `postgres`), a change at the PDP reaches an instance at most `access.pdp.cache_ttl` later. A revoked grant can stay active on a read route for this time.

### 3.18 The PDP down, slow or wrong

Pupitre fails closed (P 10.3). It never sends `context.reason` to the client.

| Case | Answer | Log line |
|---|---|---|
| `true` with no ceiling, or with `max_hosts` on a run action | The operation continues (3.11). | `access.decision` |
| `false` with no reason, or a reason other than those below | `403 forbidden` | `access.decision` |
| `false` with a reason of P 17.1 | `403 approval_cannot_wait` (3.19) | `access.decision` |
| `false` with `budget_exceeded` | `403 forbidden`. Pupitre declares no budget, so a correct PDP never gives it. | `access.decision` |
| `true` with a ceiling that the action does not list, or a ceiling value that is not an integer from `min` | `403 forbidden` (P 7.5) | `access.ceiling_unenforceable` |
| No connection, a timeout, a status other than 200, or a body that is not a valid answer | `503 pdp_unavailable` | `access.pdp_failed` or `access.pdp_invalid_answer` |

A PDP outage never changes `/readyz` (5.27). The action document, `/livez` and `/readyz` still answer during an outage.

### 3.19 Approvals

Each action follows section 17 of the protocol (P 5.2b). A grant with `confirm` makes the PDP answer a reason of P 17.1 to a question of a key.

No route of Pupitre can wait (P 17.7a). The API has no result that tells the caller that an action waits. It has no control argument of P 17.5. Thus:

- When the answer to the use has a reason of P 17.1, Pupitre refuses the call with HTTP 403 and the body `{"error":"approval_cannot_wait"}`. It runs nothing, computes no effect and submits no request.
- A person never gets such a reason (P 17.8). A person thus never sees this refusal.
- A key with a `confirm` grant on `run.apply` thus cannot start an Apply through the HTTP API. Section 7.13 lists this limit.

### 3.20 Routes with no action

A route that runs no action of the action document follows P 10.1c:

- The page shell and the static files (5.28), `GET /api/session` (5.8), `GET /api/seal-key` (5.24) and `POST /api/runs/{r}/signer` (5.22) need a valid token. For each request, Pupitre asks the action `access` on S, with no `context.usage`. The route runs only after a `true` answer. The answer can be a kept answer (3.17).
- The signer route then checks the channel of the run (4.24). A channel that does not match the run gives `403 wrong_channel`.
- The routes of the ops listener (`/livez`, `/readyz`, `/metrics`) need no token and ask nothing. They are on a second listener that the edge MUST NOT reach (7.2).

Each other route of 5.7 has an action. A route of the router with no action and no line in this section gives `403 forbidden`, asks nothing, and writes the log line `access.no_rule`. A test of the server fails when a route of the router has neither.

### 3.21 The errors of the access layer

Section 5.4 owns the closed list of error codes. The access layer uses these codes:

| Status | Code | Cause |
|---|---|---|
| 401 | `unauthenticated` | No token, a token that is not valid, or two copies of the token header |
| 403 | `forbidden` | A `false` answer, an answer that Pupitre treats as `false`, or a route with no rule. The body has `action`. |
| 403 | `approval_cannot_wait` | A reason of P 17.1 (3.19). The body is exactly `{"error":"approval_cannot_wait"}`. |
| 403 | `ceiling_exceeded` | More hosts than the ceiling `max_hosts` of the answer (3.11) |
| 403 | `apply_disabled` | An Apply, or a Check that holds hosts, in the mode `open` without `runner.allow_apply_in_open_mode = true` (3.22) |
| 403 | `wrong_channel` | The signer route gets a channel that does not match the run (3.20) |
| 403 | `read_only_store` | A write of a file with `storage.read_only = true` (2.32, 3.13). The body has no member `action`. |
| 404 | `not_found` | An unknown item after 3.14, a feature that is off, or a ProcurAuth route in the mode `open` |
| 400 | `invalid_options_request` | A query string of the options route that is not valid |
| 503 | `pdp_unavailable` | The PDP gave no valid answer in time |

The member `action` of `forbidden` is the action of the route. The question that the PDP refused does not change it. So a `403` does not show whether an item exists.

### 3.22 The mode `open`

The mode `open` sends no question. The subject of each request is `-`. These process rules still apply:

- With `runner.allow_apply_in_open_mode = false`, a run request of the mode `apply` gives `403 apply_disabled`. A Check that holds hosts (4.5) gives the same answer. A plain Check still runs.
- With `storage.read_only = false`, the action `file.write` is published, and the mode `open` asks no question. So each person who reaches the page can write each file of the volume. This person can change the code that a Check runs. With `true`, no person can write a file through Pupitre (2.32).
- Thus `runner.allow_apply_in_open_mode = false` does not protect the hosts against a person who can reach the page (7.13).
- With `runner.allow_apply_in_open_mode = true`, each run request runs.
- `runner.max_hosts` applies to each run (3.11).
- With `runner.server_key_store = true`, each person who reaches the page can also list, read and delete the keys that the server stores (5.25). A stored blob is encrypted, and it needs its passphrase.
- The key `runner.allow_apply_in_open_mode` is forbidden in the mode `authzen` (6.16).

### 3.23 The interface in the code

The module `crates/pupitre/src/access/` holds the trait `Access` and the enum `AnyAccess` with the variants `Open` and `Authzen`. The server calls only this interface. The code of `crates/pupitre/src/access/mod.rs` gives the exact signatures:

| Function | Role |
|---|---|
| `authenticate(values)` | Steps 1 and 2 of P 10.0, with the values of the token header. It gives the subject, or `Unauthenticated`. |
| `decide_access(subject)` | The question `access` of 3.20. |
| `decide(subject, question, policy)` | One use. It gives the ceilings, or a refusal. `policy` tells if a kept answer can serve (3.17). |
| `decide_unknown(subject, action)` | The question of 3.14. It gives `NotFound` or `Forbidden`. |
| `visible(subject, items, budget)` | The display filter of 3.15. It gives the visible items and the place where the budget stopped. |
| `action_document()` | The bytes of 3.12, or none in the mode `open`. |

### 3.24 Conformance

The test run of the access layer runs the series U of the ProcurAuth conformance suite against Pupitre, at the commit of 8.9 (8.12). A required case that fails stops the release. The suite never skips a required case.
