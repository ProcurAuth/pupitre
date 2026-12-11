# Access and ProcurAuth

Pupitre has no login of its own. It keeps no list of users, and no run record holds a name. The key `access.mode` has two values: `open` and `authzen`. The block `access` is mandatory and has no default, so no instance gets the mode `open` by error. Part 3 of the [specification](03-access.md) has the rules.

## The two modes

| | `open` | `authzen` |
| --- | --- | --- |
| Token | None. The subject is `-`. | An identity token on each request |
| Who guards the page | The reverse proxy | The edge and the PDP |
| Questions | None | One or more for each request |
| `run.apply`, and `run.check` for a Check that holds hosts | Refused with `403 apply_disabled`, unless `runner.allow_apply_in_open_mode = true` | Decided by the PDP |
| `file.write` | Permitted for each request, unless `storage.read_only = true` | Decided by the PDP, unless `storage.read_only = true` |
| The two ProcurAuth routes | `404 not_found` | Served |

The mode never changes the other routes. A feature that the configuration turns off is absent. Its routes give `404 not_found`, and the action document does not list its actions.

| Configuration | Published actions |
| --- | --- |
| `runner.enabled = true` and `runner.server_key_store = true` | `file.read`, `file.write`, `run.check`, `run.apply`, `key.read`, `key.write` |
| `runner.enabled = true` and `runner.server_key_store = false` | `file.read`, `file.write`, `run.check`, `run.apply` |
| `runner.enabled = false` | `file.read`, `file.write` |

With `storage.read_only = true`, no row lists `file.write`. The read-only store is not a feature that is off. The routes that write a file stay, and they give `403 read_only_store` (part 2.32 of the specification). In the mode `authzen`, a person who cannot read the node gets the ordinary refusal of a write first.

## The mode open

The mode `open` asks no question. A reverse proxy MUST authenticate each person before the main listener. Pupitre then trusts each request. The mode writes the warning `access.mode_open` at each start.

The key `runner.allow_apply_in_open_mode` is mandatory in this mode when `runner.enabled = true`. The mode `authzen` forbids it. The value `false` refuses each Apply. It also refuses a Check that holds hosts. A plain Check still runs. The value `true` lets each run request run, and it writes the warning `runner.apply_in_open_mode`.

With `storage.read_only = false`, each person who reaches the page can write each file of the volume. That person can thus change the code that a Check runs. A person with `file.write` has the power of a person with `run.apply`. So `runner.allow_apply_in_open_mode = false` does not protect the hosts from a person who reaches the page. Section 7.13 of the specification gives the details.

With `runner.server_key_store = true`, each person who reaches the page can also list, read and delete the keys that the server stores. A stored blob is encrypted, and it needs its passphrase.

### The host check

A rebound DNS name can make a name of an attacker point to the main listener. The host check stops this attack. It runs first on each request of the main listener, also a `GET`.

- The key `server.allowed_hosts` lists the values of `Host` that the listener serves. An entry is a host name, an IPv4 address or an IPv6 address in brackets, with an optional port. An entry has no wildcard.
- The request MUST have exactly one header `Host`. Its value MUST equal an entry, with no difference of case.
- A request with another `Host` gets `421 misdirected_request`.
- When the key is absent and `server.listen` is a loopback address, the list is `localhost`, `127.0.0.1`, `[::1]` and the address of `server.listen`.
- The key is mandatory when `server.listen` has another address. Its absence stops the start.
- The proxy MUST send the public name of the service in `Host`. The key MUST list that name.

The ops listener has no host check. The edge MUST NOT reach it.

## The mode authzen

In the mode `authzen`, Pupitre is a PEP of [ProcurAuth](https://github.com/ProcurAuth/procurauth). An edge signs an identity token and sends it in a header. Pupitre checks the token, then asks a decision point (PDP) before each operation. A PDP that does not answer gives `503`, never a grant.

This `access` block makes Pupitre check the tokens of an edge and ask a PDP:

```hcl
access {
  mode = "authzen"

  identity {
    header           = "X-Identity-Token"
    issuer           = "https://edge.example.invalid"
    audience         = "pupitre"
    public_keys_file = "/run/secrets/edge/jwks.json"
    max_age          = "5m"
    clock_skew       = "1m"
  }

  pdp {
    url             = "https://pdp.example.invalid:4182"
    token_file      = "/run/secrets/pdp/token"
    ca_file         = "/run/secrets/pdp/ca.pem"
    plain_http      = false
    timeout         = "500ms"
    cache_ttl       = "30s"
    max_connections = 4
  }
}
```

The configuration reference lists each key of the block, its range and its default.

### The identity token

- The algorithm is `Ed25519` or `ES256`. The header `typ` is `JWT`.
- The claim `iss` equals `access.identity.issuer`. The claim `aud` is `access.identity.audience`, or an array that holds it.
- The life of the token, `exp` minus `iat`, is not above `access.identity.max_age`. The skew `access.identity.clock_skew` applies to `iat`, `exp` and `nbf`. Both keys are whole seconds.
- The public keys are a JWK Set or PEM text, with 1 to 16 keys. A JWK Set with more than one key needs a different `kid` in each key. A PEM key gets its RFC 7638 thumbprint as `kid`.
- With more than one key, the token MUST have a `kid` of the set.
- A token with the `sub` value `-` gives `401 unauthenticated`, because `-` is the subject of the mode `open`.
- Pupitre reads the token only from the configured header. Two copies of the header give `401 unauthenticated`.

Pupitre sends only `sub` to the PDP. It never uses `owner` in a decision.

### The link to the PDP

- The link uses TLS with the CA file. A URL with the scheme `http` needs `access.pdp.plain_http = true`. Pupitre then writes the warning `access.pdp_plain_http` at start.
- The credential of Pupitre at the PDP goes in a header `Authorization: Bearer`. It is a secret, so the file accepts it only with `_env` and `_file`.
- At most `access.pdp.max_connections` requests go to the PDP at one time. A request that waits longer than `access.pdp.timeout` for a place gives `503 pdp_unavailable`.

The service id is `access.identity.audience`. It is the member `server` of the action document, and the id of the resource of type `service`.

## The resource tree

```text
service                      access.identity.audience
└── volume                   the id of the volume
    └── inventory            the name of an inventory
        └── playbook         the path of a playbook
```

An instance serves one volume, so the tree has one node of type `volume`. A playbook node is always below an inventory. The same playbook under two inventories is two nodes. Each such node is a pair.

A grant on a node covers each node below it, also a pair that a person adds later. A grant of `run.apply` on `inventory:production` covers each pair of `production`. The tree has no host node. The ceiling `max_hosts` bounds the hosts of a run.

Pupitre builds the chain of ancestors of a node from the volume, never from a value of the request.

## The actions

| Action | Node | What it permits |
| --- | --- | --- |
| `file.read` | volume or inventory | Read the tree, the pair views, the files, the plans, the host variables, the Ansible options and the Rules page. Read the runs of an inventory, with their events and output. |
| `file.write` | volume or inventory | Write a whole file, edit one value of a file and create files. It does not exist with `storage.read_only = true`. |
| `run.check` | pair | Start a Check of a pair. Stop a Check. |
| `run.apply` | pair | Start an Apply of a pair. Stop an Apply. |
| `key.read` | service | List the keys that the server stores. Read one stored blob. |
| `key.write` | service | Store a key on the server. Delete a stored key. |

The actions `key.read` and `key.write` exist only with `runner.enabled = true` and `runner.server_key_store = true`. The actions `run.check` and `run.apply` exist only with `runner.enabled = true`.

No action gives a vault password, a passphrase or a private key. The server never holds them in clear.

A playbook file runs as code on the hosts. So `file.write` on the volume node is as strong as `run.apply` for an attacker. Grant it with care. A Check that has a task with `check_mode: false` can change a host. Grant `run.check` on such a playbook with the same care as `run.apply`.

Pupitre has no MCP endpoint. The action document publishes the actions with their names and their types. A later MCP binding can thus use the same names.

### The node of a request

- A file under `<inventories_dir>/<inventory>/` maps to the node of that inventory. Each other file maps to the volume node. The name in the path makes the inventory node, also when the folder does not exist. So `file.write` on the volume node lets a person create an inventory.
- A pair view, a plan, the host variables and the Ansible options ask `file.read` on the volume node and on the inventory node.
- The Rules page asks `file.read` on the volume node.
- The reads of the runs ask `file.read` on the inventory node of the run.
- A run request asks `run.check` or `run.apply` on the pair of the request. `Stop` asks the action of the run mode on the pair of the run.
- The stored keys ask `key.read` or `key.write` on the service node.

A request that names the files of more than one node asks one question for each node. Each answer MUST be `true`.

## The ceiling max_hosts

The actions `run.check` and `run.apply` have the ceiling `max_hosts`. It is the most hosts of one run. The action document declares it with the minimum 1 and the maximum `runner.max_hosts`.

- The bound that applies is the ceiling that the PDP gives with its answer, when the answer has one.
- A count of hosts above this ceiling gives `403 ceiling_exceeded`.
- A count above `runner.max_hosts` gives `422 limit_exceeded`.
- Pupitre never runs a part of the hosts.

In the mode `open`, only `runner.max_hosts` applies.

## Lists and the options route

A list shows only the items that the subject can see. The tree and the options route are lists. A `true` answer for the display never lets an operation run.

- The volume is in the tree when `file.read` with the match `subtree` is `true` on the volume node. An inventory is in the tree when the same question is `true` on its node.
- The playbooks are in the tree when `file.read` with the match `node` is `true` on the volume node.
- A subject with `file.read` on the inventory `staging` only sees the volume id and `staging`. It sees no playbook.
- A failure of the PDP gives `503 pdp_unavailable`, never a shorter list.

`access.options_max_questions` bounds the questions of one list request. It MUST be at least 2 plus `limits.max_inventories`, else the start stops. `access.options_page_items` bounds one page of the options route.

## Unknown and forbidden

A subject without the right learns nothing about an item that exists. A read route or a `Stop` that names an unknown inventory, playbook or run asks the action of the route first. A `false` answer gives `403 forbidden`. A `true` answer gives `404 not_found`.

Pupitre asks this question at each request and never uses a kept answer. The `403` has the same status, headers and body as each other refusal of the route. The member `action` of `forbidden` is always the action of the route. In the mode `open`, an unknown item gives `404 not_found`.

## The ProcurAuth routes

| Route | Content |
| --- | --- |
| `GET /.well-known/procurauth/actions` | The action document. It needs no token. Pupitre builds it one time at start. |
| `GET /.well-known/procurauth/resources` | The options route. It lists the children of a node, page by page, for the nodes that the subject can see. |

Both routes give `404 not_found` in the mode `open`. They are at the root of the listener, with no path prefix. When a proxy publishes Pupitre under a prefix, the edge maps the path `/.well-known/procurauth/` of the origin to the same path of Pupitre.

## Routes with no action

The page shell, the static files, `GET /api/session`, `GET /api/seal-key` and `POST /api/runs/{r}/signer` run no action. They need a valid token. For each request, Pupitre asks the question `access`. The route runs only after a `true` answer.

The routes of the ops listener need no token and ask nothing. A route with no action and no rule gives `403 forbidden` and the log line `access.no_rule`.

## Errors

| Status | Code | Cause |
| --- | --- | --- |
| 401 | `unauthenticated` | No token, a token that is not valid, or two copies of the header |
| 403 | `forbidden` | The PDP answered `false`, or the route has no rule. The body has the member `action`. |
| 403 | `ceiling_exceeded` | More hosts than the ceiling `max_hosts` of the answer |
| 403 | `apply_disabled` | An Apply, or a Check that holds hosts, in the mode `open` with no `runner.allow_apply_in_open_mode = true` |
| 403 | `approval_cannot_wait` | The grant needs an approval, and no route of Pupitre can wait |
| 403 | `wrong_channel` | The signer route gets a channel that does not match the run |
| 403 | `read_only_store` | A write of a file with `storage.read_only = true` |
| 404 | `not_found` | An unknown item after the check, a feature that is off, or a ProcurAuth route in the mode `open` |
| 400 | `invalid_options_request` | A query string of the options route that is not valid |
| 421 | `misdirected_request` | A `Host` value that `server.allowed_hosts` does not list |
| 503 | `pdp_unavailable` | The PDP gave no valid answer in time |

## The PDP down, slow or wrong

Pupitre fails closed. It never sends the reason of the PDP to the client.

| Case | Answer |
| --- | --- |
| `false` with no reason | `403 forbidden` |
| `false` with an approval reason | `403 approval_cannot_wait` |
| `true` with a ceiling that the action does not list, or a ceiling that is not an integer from the minimum | `403 forbidden` |
| No connection, a timeout, a status other than 200, or a body that is not valid | `503 pdp_unavailable` |

A PDP outage never changes `/readyz`.

## Revoked grants

The library keeps the answers of the PDP for `access.pdp.cache_ttl` at most. The value `0s` keeps no answer. A failure is never kept.

Each write and each run asks the PDP with no kept answer. A revoked grant thus stops them at once. The question `access` of the signer route is the exception. A page polls this route often, so Pupitre keeps a `true` answer to it for the same time.

A read route can use a kept answer. Each instance has its own cache. So a revoked grant can stay active on a read route for `access.pdp.cache_ttl`.

## Approvals

No route of Pupitre can wait for an approval. A key with a grant that has `confirm` cannot use that action through the API. It gets `403 approval_cannot_wait`. A person never gets this refusal. A key with `confirm` on `run.apply` thus cannot start an Apply. [Security model](SECURITY-MODEL.md) lists this limit.

## Conformance

The command `tests/conformance/run.sh` runs the series U of the ProcurAuth conformance suite against the access layer. It needs a local checkout of `ProcurAuth/procurauth`. A required case that fails stops the release.
