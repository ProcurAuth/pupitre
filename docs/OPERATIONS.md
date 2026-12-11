# Operations

This page tells how to run Pupitre: start, stop, logs, metrics, the stores, the runner node and the upgrade. The words in this page are the words of the [configuration reference](configuration-reference.md).

Pupitre can run playbooks as root on production hosts. Treat it as one of the most sensitive programs of your system. Read the [security model](SECURITY-MODEL.md) before you open the port to other people.

## Start and stop

Run the binary with `pupitre serve --config <path>`. The path is absolute. The command checks the configuration, runs the start checks, opens the two ports and serves. A failed check stops the start before a port opens. The error names the key, the expected value and the value found.

The user that runs Pupitre has no login session and no user manager of systemd. The start stops when `/run/user/<uid>/bus` or `/run/user/<uid>/systemd/private` exists for this user. Do not put this user in the group `docker`. Do not forward an SSH agent as this user.

### A service unit

This unit file starts Pupitre with systemd.

```ini
[Unit]
Description=Pupitre
After=network-online.target
Wants=network-online.target

[Service]
User=pupitre
ExecStart=/usr/local/bin/pupitre serve --config /etc/pupitre/pupitre.hcl
KillMode=process
Delegate=yes
RuntimeDirectory=pupitre
RuntimeDirectoryMode=0700
RuntimeDirectoryPreserve=yes
Restart=on-failure
RestartSec=5s

[Install]
WantedBy=multi-user.target
```

- `KillMode=process` stops only the main process. The `ansible-playbook` child and the broker and signer of a run stay alive. The next start adopts them. The default `KillMode=control-group` kills them, and the runs become `lost`.
- `Delegate=yes` gives Pupitre a subtree of cgroup v2. The value `delegated` of `runner.cgroup` needs it.
- `RuntimeDirectory=pupitre` makes the folder `/run/pupitre` on `tmpfs`. Set `runner.secrets_dir` to this folder. Never use a folder below `/dev/shm`, because the sandbox gives `/dev/shm` to each run.
- `RuntimeDirectoryPreserve=yes` keeps the folder of a run that the next start adopts.

A restart of a container kills the children, so each run in progress becomes `lost`. Adoption needs the same machine and the same process namespace.

### Stop

Pupitre stops on `SIGTERM` or `SIGINT`. It writes `server.stop` with the signal name. It waits at most `server.shutdown_grace` for the requests in progress. A panic stops the process at once, because the release build uses `panic = "abort"`. A supervisor must restart Pupitre.

### Adoption after a restart

At start, the runner node reads each run that it owns and that is `running`. It adopts a run when the child is the same process: the boot id and the start time of the process are the same. It then reads the output from the offset that the store holds.

- A run with a child that is gone becomes `lost` with the reason `process_gone`. The hosts can be in a half state.
- An adopted run has no relay. Its open SSH connections continue. Each new connection fails, and its host becomes `unreachable`. The run ends with its child or at `runner.run_timeout`.
- The record of an adopted run keeps the key exchange methods that the runner node wrote before the restart.
- The seal key is a new key at each start. A run that is still `starting` and has sealed inputs for the old key ends with `sealed_unreadable`.
- A record with no valid MAC is not adopted. The run ends `failed` with `record_not_authentic`.

## Network

| Listener | Key | What it serves | Who reaches it |
| --- | --- | --- | --- |
| Main | `server.listen` | The page and the API | Only the edge or the proxy |
| Ops | `server.ops_listen` | `/livez`, `/readyz` and `/metrics` | Only the operator network |

Pupitre has no TLS. The edge or the proxy must give HTTPS to the page, because the page key needs a secure context (`HTTPS` or `localhost`). For secrecy against a future quantum computer, set the edge to offer the hybrid key exchange `X25519MLKEM768`.

The main listener checks the header `Host`. The key `server.allowed_hosts` lists the values that it serves. The key is necessary when `server.listen` is not a loopback address. The proxy must send the public name in `Host`, and the list must hold that name. A request with another name gets `421 misdirected_request`.

The ops listener has no check of `Host`. Put it on a network that no browser reaches. The edge never routes to it.

In the mode `open`, a reverse proxy must authenticate each person before the main listener. Pupitre then trusts each request.

### Path prefixes

Pupitre serves each route from the root `/`. It has no key for a path prefix. A proxy can publish Pupitre under a prefix, for example `/pupitre/`. These rules apply:

- The origin serves only this Pupitre (7.2 rule 15). A prefix on a host that serves another application is outside the security model.
- The proxy removes the prefix before it calls Pupitre. The address `/pupitre/api/session` reaches Pupitre as `/api/session`.
- The proxy redirects `/pupitre` to `/pupitre/`. Pupitre cannot tell the two addresses apart.
- One Pupitre can have two prefixes. Give each prefix the same access rule in the proxy.
- The proxy sends the public name in `Host`, and `server.allowed_hosts` lists it (7.4).
- Pupitre reads no header that names a prefix, for example `X-Forwarded-Prefix`.
- A proxy that keeps the prefix is an error. Pupitre gets `/pupitre/api/session`, which is not a route, and gives `404 not_found`. The page cannot load its files.
- In the mode `authzen`, the edge reads the action document at `/.well-known/procurauth/actions` of Pupitre, with no prefix. Map this path of the origin to the same path of Pupitre.

The example for nginx. The final `/` of the URL in `proxy_pass` makes nginx remove the prefix. The `location =` block redirects the address with no final `/` and keeps the query string. The line `Host $http_host` sends the host name with the port, so `server.allowed_hosts` matches it.

```nginx
location = /pupitre {
    return 308 /pupitre/$is_args$args;
}

location /pupitre/ {
    # Add the authentication of 7.2 rule 3 here in the mode open.
    proxy_pass         http://pupitre-backend.example.test:8080/;
    proxy_http_version 1.1;
    proxy_set_header   Host $http_host;
    proxy_set_header   X-Request-Id $request_id;
}
```

The example for Traefik, as a file of the dynamic configuration. The middleware `StripPrefix` removes `/pupitre`. The router of the strip has the prefix `/pupitre/`, so it does not match the address with no final `/`. A second router redirects that address and keeps the query string. Each router has `tls: {}`, so the router serves HTTPS.

```yaml
http:
  routers:
    pupitre:
      rule: "Host(`pupitre.example.test`) && PathPrefix(`/pupitre/`)"
      service: pupitre
      middlewares: [pupitre-strip]
      tls: {}
    pupitre-slash:
      rule: "Host(`pupitre.example.test`) && Path(`/pupitre`)"
      service: noop@internal
      middlewares: [pupitre-redirect]
      tls: {}
  middlewares:
    pupitre-strip:
      stripPrefix:
        prefixes: ["/pupitre"]
    pupitre-redirect:
      redirectRegex:
        regex: "^(https?)://pupitre\\.example\\.test/pupitre(\\?.*)?$"
        replacement: "${1}://pupitre.example.test/pupitre/${2}"
        permanent: true
  services:
    pupitre:
      loadBalancer:
        servers:
          - url: "http://pupitre-backend.example.test:8080"
```

Change the proxy and the binary in the same step. The binary of 0.1.2 needs the prefix in the path. The binary of 0.1.3 needs the path with no prefix. Then check the result:

1. Run `curl -s https://<host>/pupitre/ | grep '<base'`. The line shows `<base href="./">`.
2. Request `https://<host>/pupitre/static/<build>/css/tokens.css`. The answer is `200`. `<build>` is the build id that the session answer and the shell give.

## Probes

| Route | Answer |
| --- | --- |
| `GET /livez` | `200` and the body `ok` while the process serves |
| `GET /readyz` | `200` and `ok` when each check holds. Else `503` and the name of the first check that fails. |
| `GET /metrics` | The metrics in the Prometheus text format |

The checks of `/readyz` are three:

- `store`: the store is open and answers. This is the result of the last poll.
- `volume`: in the profile `volume`, the last scan of the folder is within the limits of the `limits` block.
- `runner_lease`: when `runner.execute = true`, the runner loop has started. The flag never goes back to false.

A PDP outage never changes `/readyz`.

## Logs

Pupitre writes the log on the standard error. Each line is one JSON object. A line has `t`, `level`, `event` and the fields of the event. A line of a request also has `request_id`. The key `log.level` is the lowest level that Pupitre writes.

A log line never holds a secret, a token, the content of a file or a value that a person typed. Only the event `access.decision` names a person, in the field `subject`.

These events are the first ones to watch.

| Event | Level | What it means |
| --- | --- | --- |
| `server.start`, `server.config`, `server.stop` | info | The start, the effective configuration with the secrets hidden, and the stop. |
| `access.mode_open`, `runner.apply_in_open_mode`, `runner.sandbox_none`, `access.pdp_plain_http`, `telemetry.plain_http` | warn | A setting that weakens the deployment. Pupitre writes each one at each start. |
| `run.created`, `run.started`, `run.finished` | info | The life of a run. `run.finished` has the status, the reason and the run hash. |
| `run.refused` | warn | A run got `host_busy` or `runner_busy`. |
| `run.lost`, `run.adopted` | warn | A run was lost or adopted after a restart or a change of the runner node. |
| `run.signer_lost` | warn | The page was away for `runner.signer_lost_grace`, so the run stopped. |
| `run.ssh` | warn | The broker refused or lost a connection. The field `reason` is `peer`, `request`, `host_key`, `connect`, `kex`, `auth`, `timeout` or `limit`. |
| `run.module_refused` | warn | A task used a module that `playbooks.modules` does not list. |
| `runner.lease_taken`, `runner.lease_lost` | info, warn | The runner lease moved (profile `postgres`). |
| `runner.store_error`, `store.unavailable`, `volume.poll_failed` | error, warn | The store failed. |
| `volume.limit_exceeded`, `volume.rescan_rejected` | error, warn | The folder is above a limit, or the rescan refused a changed file. |
| `store.mac_invalid`, `relay.mac_refused`, `lease.seal_key_refused` | warn | A row of the store has a wrong MAC. Someone wrote the store, or the keys differ. |
| `file.written`, `file.edit`, `file.changed` | info | A write of a file, a value edit, or an external change that the rescan found. |
| `store.seed.done` | info | The seed ended at start. It gives `path`, `files`, `created`, `unchanged`, `kept`, `deleted`, the paths of the `kept` files and `duration_ms`. |

Part 6 of the [specification](SPECIFICATION.md) lists each event with its fields.

## Metrics

`GET /metrics` on the ops listener gives these metrics. No label holds a person, a node id, a host name or a value.

| Metric | Type | Labels |
| --- | --- | --- |
| `pupitre_http_requests_total` | counter | `route`, `status` |
| `pupitre_http_request_seconds` | histogram | `route` |
| `pupitre_pdp_requests_total` | counter | `result` |
| `pupitre_pdp_cache_hits_total` | counter | |
| `pupitre_store_errors_total` | counter | `method` |
| `pupitre_runs_total` | counter | `mode`, `status` |
| `pupitre_runs_live` | gauge | |
| `pupitre_runs_refused_total` | counter | `code` |
| `pupitre_signatures_total` | counter | `result` |
| `pupitre_volume_refused_files` | gauge | |
| `pupitre_plans_total` | counter | `status` |
| `pupitre_plan_seconds` | histogram | |
| `pupitre_telemetry_spans_dropped_total` | counter | |

With `telemetry.enabled = true`, Pupitre also exports spans with OTLP over HTTP. Set each telemetry value in the file. Pupitre never reads an `OTEL_*` variable.

## The profile `volume`: the folder and the SQLite file

The folder is the Ansible folder. The SQLite file keeps the run state. Keep both on a local disk. A network file system is not supported: the locks are a best effort and WAL needs shared memory.

- At start, Pupitre takes an exclusive `flock` on the root of the folder and on the file `<storage.sqlite.path>.lock`. A second instance on the same folder fails to start with a message that names the key.
- The folder must be a folder mount. A single-file bind mount stops the start.
- With `storage.read_only = false`, Pupitre makes a write probe at start. A folder that it cannot write stops the start. It writes the edited files and the folder `.history/`, and no other file in the folder, except the probe file that it removes at once. With `true`, it writes nothing (see "Run a read-only store"). The folder `.history/` holds one file for each version of each path. Add `.history/` to the ignore file of Git if the folder is a repository.
- Pupitre ignores each name that starts with a dot. It never reads or writes a folder of `storage.volume.excluded_dirs`.
- The rescan finds a change that another tool makes, for example `git pull`. The period is `storage.volume.rescan_interval`. The rescan makes no version. The next write of the path stores the external version.
- A file that a rule of the safe subset refuses stays in the tree, marked in red. It blocks Check and Apply only for the pairs that use it.
- The SQLite file uses WAL. The keys `storage.sqlite.path` and `storage.sqlite.max_bytes` set the place and the size limit. At the size limit, a new run gets `store_over_limit`.
- A folder that is above a limit of the `limits` block stops the start in this profile. After the start, Pupitre keeps the last good model and writes `volume.limit_exceeded`. A write then gives `store_over_limit`. Remove the extra files in the folder.

## The profile `postgres`: the database

PostgreSQL holds the files, their versions and the run state. Several instances share the database. Each instance serves the page and the API.

- Make an empty database and an account. At the first start, Pupitre makes the base schema in one transaction and writes the key check.
- Use one database for one volume, and let only Pupitre connect to it. The tables are in the schema `pupitre`. Pupitre stops at start when another account, that is not a superuser, has the right `CREATE` on this schema. Pupitre also stops when the database holds a second volume.
- Set `storage.postgres.tls_mode = "verify-full"` for each database that is not on the same host. Then give the keys `ca_file` and, for a host that is an IP address, `server_name`. With `disable`, the password and the data cross the network in clear text.
- All instances of one store must have the same `storage.secret_key`. A different key stops the start with the message `storage.secret_key does not match the key of the store`.
- The poll period is `storage.postgres.poll_interval`. An instance sees a change of a file at its next poll. A transaction that stays open can delay the poll up to `storage.postgres.statement_timeout`.
- With `storage.read_only = false`, the account of `serve` can write files, and files run as code. With `true`, it writes no file, but it still writes the run tables. In both cases it can insert run rows. The MAC of a run record makes the runner refuse a forged run.
- During a failover of PostgreSQL, a wait for a signature can end at `runner.ssh_sign_timeout`. The host then becomes `unreachable`.
- A folder that is above a limit does not stop the start. The model keeps no file, a write gives `store_over_limit` and `/readyz` fails with `store`. The model loads again at each poll. Remove the extra rows outside the API.

## Seed a PostgreSQL store from the image

Use the seed when the Ansible files are part of a container image. At each start, `serve` creates the files that the store never held. It never changes a file that the store holds.

Pupitre publishes no container image. You build the image and you put the Ansible folder in it. This line of a Dockerfile is an example. `<gid>` is the group of `serve`.

```dockerfile
COPY --chown=0:<gid> --chmod=u=rwX,g=rX,o= ansible/ /var/lib/pupitre/seed/
```

Root owns the folder and the group of `serve` can only read it. Pupitre never writes the seed folder, and the user of `serve` has no write right on it. So a process that runs as `serve` cannot change the files that the next start seeds.

To seed a store:

1. Put the Ansible folder in the image, with the owner, the group and the modes of the example line.
2. Add the key `seed_path` to the block `storage.postgres`. Give the absolute path of the folder.
3. Start the instances. Read the event `store.seed.done` in the log.

```hcl
storage {
  postgres {
    seed_path = "/var/lib/pupitre/seed"
  }
}
```

The seed reads the folder as `import-volume` does. It uses the layout keys of `storage.volume`. These rules apply to the folder:

- The user of `serve`, or root, owns each file and each folder. Root is the better owner (see the example line). No file and no folder has a write bit for the group or the other users. The mode `u=rwX,g=rX,o=` meets this rule.
- The folder holds no link, and no file with more than one hard link.
- The folder has no `.history/`. The seed ignores each name that starts with a dot, but `.history/` makes the image larger.
- The folder can be read-only. Pupitre never writes to it.
- A file that breaks a rule of the safe subset stops the start. `import-volume` imports such a file with a warning, but the seed does not.
- An absent folder, a folder with no file, and a folder above `limits.max_volume_files` or `limits.max_volume_bytes` stop the start. The message names the key `storage.postgres.seed_path` and the path.

The seed does these things:

- It creates each file that the store never held. The version has the kind `create`. The event `store.seed.done` tells the provenance.
- It never changes, moves or deletes a file that the store holds. A file with the same bytes counts `unchanged`. A file with other bytes counts `kept`, and the event names its path.
- It does not create a path again after `import-volume` deleted it. The event counts such a path as `deleted`.
- Two replicas can start at the same time. Each path gets one version. After a crash, the next start completes the seed.

The seed needs `storage.read_only = false`. With `true`, the key `seed_path` stops the start.

An instance that has `seed_path` also needs `runner.enabled = true` when a playbook holds a task. Without the runner, the rule A1 refuses the module of the task, and the start stops.

Three notes help in a cluster. A ConfigMap mount holds symbolic links, and the seed refuses links, so put the files in the image. The ports open after the seed, so a slow first seed needs a startup probe, not only a liveness probe. After an upgrade, a file that a new rule refuses stops the start. Fix the image, or remove `seed_path`.

The seed reads and checks the folder before it opens a connection to the database. A bad folder stops the start with no database access. Run `pupitre check-files --config <file>` as the user of `serve`. Use the line `USER <uid>` of the Dockerfile, or `docker run --user <uid>` on the built image. `<uid>` is the user of `serve`.

The command finds each fault before a deploy. It reads no secret, opens no connection and prints one line for each fault. It prints `ok: N files` and exits with 0 when the folder is good.

**The drift.** The folder of the image and the store are two copies. A file of the folder that changes after the first start is not applied. An edit in the page stays, and the page never writes back to the folder. To apply a changed file, run `import-volume`, or edit the file in the page. `import-volume` makes the store equal to the folder, so it replaces and it deletes.

## Run a read-only store

Use a read-only store when another tool owns the files. Examples are a Git repository that a sidecar keeps current, and a volume that you mount read-only. Set `storage.read_only = true` in the block `storage`.

With `true`, these rules apply:

- Pupitre writes no file of the volume. The routes `PUT`, `PATCH` and `POST` of `/api/files` give `403 read_only_store`.
- The page shows the tag `read-only` on the volume. It shows no button `New` and no switch `Edit`.
- In the mode `authzen`, Pupitre does not publish the action `file.write`. Remove it from the grants of this instance.
- `storage.volume.history_keep` and `storage.postgres.seed_path` are forbidden. The start stops when you set one of them.
- Checks and Applies work. A run reads a copy of the files, and the run state stays writable in SQLite or in PostgreSQL.
- `import-volume` stops with exit code 1. `export-volume` works.

In the profile `volume`, mount the folder read-only, or keep it writable and let the tool write it. A read-only mount needs `read_only = true`. With `false`, Pupitre makes the write probe, and a folder that it cannot write stops the start. Version 0.1.1 started on such a folder and gave `503 store_unavailable` to each write.

With `true`, Pupitre makes no probe, removes no temporary file and never makes `.history/`. It takes the lock on the root as with `false`, so a read-only mount works. With a Git sidecar, make the first clone in an init container, because an empty read-only volume stops the start. The rescan still reads each change that the other tool makes, for example `git pull`. The period is `storage.volume.rescan_interval`.

In the profile `postgres`, the account of `serve` still writes the run tables. It needs no other right. Fill the store before the first start of a read-only instance, with `import-volume` and a configuration file that has `read_only = false`. A read-only store that holds no file stops the start, with the message `storage.volume "<id>" is a read-only store and holds no file` or `storage.postgres is a read-only store and holds no file`.

## The runner lease

In the profile `postgres`, one instance at a time is the runner node. It holds the lease `runner`. Each instance with `runner.execute = true` tries to take the lease. It tries again at each `runner.lease_ttl / 3`.

- Each write of the state of a run carries the `generation` of the lease. The store refuses a write with another `generation`. A paused node that wakes after a takeover cannot write.
- When the renew of the lease fails for `runner.lease_ttl`, the runner node stops each child. It writes `runner.lease_lost`. It then polls the lease again, as an instance that serves.
- When another instance takes the lease, it marks each run of the old node `lost` with the reason `node_changed`. It does this `runner.lease_ttl` plus `runner.cancel_grace` after the take, not before.
- A node that pauses can start one child after the takeover. The fences stop it at its first write, and the page signs nothing for it.
- An instance with `runner.execute = false` never starts a run. It still accepts run requests and writes them in the store.

The profile `volume` has no lease. The one instance is the runner node. The keys `runner.lease_ttl` and `runner.input_ttl` are forbidden there.

## The runner node

The runner node is a dedicated machine or container. Only its operators have a shell on it. It reads the files of each run and the vault password. It makes the SSH connections of each run. Protect it as a key vault.

### What the node needs

- Linux 6.12 or later with Landlock of ABI 6, for `runner.sandbox = "landlock"`. A kernel that cannot enforce it stops the start.
- ansible-core 2.19 or 2.20. With the sandbox `landlock`, a later version stops the start. The reason is a fact of ansible-core 2.21: it makes a Unix socket below `TMPDIR`, and the sandbox refuses it.
- The `ssh` client of OpenSSH 8.9 or later.
- A file `runner.known_hosts_file` with one line for each host name of the inventory, never for an address.
- `runner.ansible_python` with the path of the interpreter that `ansible-playbook --version` shows as `python version`.
- `runner.secrets_dir` on `tmpfs`, outside `/dev/shm`, with the mode 0700 and at most 25 bytes in the path.

### Network rules

The sandbox does not control UDP. A run can send data out in DNS queries. Add a network rule on the runner node. Let it reach only the SSH ports of the hosts and one DNS resolver.

### The cgroup

The key `runner.cgroup` is `delegated` or `none`.

- With `delegated`, the node makes one cgroup for each run below the subtree that the service manager gave. The cgroup has `pids.max` from `runner.run_max_pids` and `memory.max` from `runner.run_max_memory`. A cancel or an end writes `cgroup.kill`, so each process of the run ends.
- With `none`, the node stops the tree of the child with signals. A process that leaves this tree can live after the run.

At start, a node with `delegated` moves its own process to the cgroup `<base>/main`, enables `+pids +memory` and removes the empty cgroups of old runs. It stops when it cannot do this. In a container, the cgroup v2 folder must be writable for the user of Pupitre.

### Run in a container

These settings were checked with a runner node in a Kubernetes pod. The check covered the start checks of 6.15, the Landlock test, the folders and the locale. It did not cover a run.

**The image.** With these items, the runner node passes the start checks of 6.15. The image can be `FROM scratch`. The items are all below `/usr`:

- glibc.
- The locale `C.utf8`, with its files.
- The OpenSSH client.
- A standalone CPython.
- ansible-core 2.20.

Each item is below `/usr`, so the sandbox needs no key `runner.sandbox_read_paths`. Pupitre sets `LC_ALL=C.UTF-8` for the child (4.19), so the locale must exist in the image. Without its files, `ansible-playbook` stops with the message `could not initialize the preferred locale`. The image also needs a line of `/etc/passwd` for the user of Pupitre. With the sandbox `landlock`, the start stops when the line is absent (6.15).

**The pod.** These settings pass the start checks with `runner.sandbox = "landlock"`:

- `runAsUser` is a user that is not root.
- `capabilities` drops `ALL`.
- `allowPrivilegeEscalation` is `false`.
- `readOnlyRootFilesystem` is `true`.
- `seccompProfile` is `RuntimeDefault`.
- The pod has no `fsGroup` and no `supplementalGroups`. A supplementary group stops the start (6.15).

The Landlock test at start passed on the kernels 6.12 and 7.1, with ABI 6.

**The folders.** The mount point of a volume, for example an `emptyDir`, belongs to root. Pupitre needs a folder of the user of the process. So `runner.work_dir` and `runner.secrets_dir` must name a sub-folder that Pupitre makes itself. Pupitre makes it with the mode 0700 and the user of the process. A key that names the mount point gives an error that starts with `runner.work_dir: expected a folder of the user of the process, found the user 0` and ends with ` (path <path>)`.

The parent folder must exist and be writable for the user of Pupitre. These keys pass the check:

```hcl
runner {
  work_dir    = "/var/lib/pupitre/runner/w"
  secrets_dir = "/run/ps/s"
}
```

Mount a volume in which the user of Pupitre can make a folder, for example an `emptyDir`, at `/var/lib/pupitre/runner` for the first key. For the second key, mount an `emptyDir` with `medium: Memory` at `/run/ps`. The path of `runner.secrets_dir` has 25 bytes at most.

**A mounted secret.** A file of a Secret volume belongs to root when the pod has no `fsGroup`. The user of Pupitre can then read it only with the mode 0444. Rule 6 of 7.2 asks the mode 0600 or 0400 for the configuration file and the key of the store. So give the key of the store with `storage.secret_key_env` from a Secret, and not with `storage.secret_key_file`. Rule 6 names only the configuration file and the key of the store. Other secrets, for example the PostgreSQL account and the PDP token, can have the mode 0444.

**The cgroup.** The value `delegated` of `runner.cgroup` needs a writable cgroup v2 subtree. A normal pod has none. Use `none` in a pod. A run then has no bound of processes and memory (4.21). A process that leaves the tree of the child can live after the run. Bound the pod with the limits of the container runtime.

### Known hosts

The broker connects only to hosts with a pinned key. It finds the key by the inventory host name. A line with a pattern, a hashed name, `@cert-authority` or `@revoked` is ignored. Pupitre does not check the lines at start. Remove the line of each host that you delete from the inventory. A line that gives one key to two names joins those names.

### Host locks and the cap of runs

A run holds its hosts when it is an Apply, or when it is a Check with a task that has `check_mode: false`. A plain Check holds nothing. Each host gives two lock keys: the host name and the address with the port. A run that conflicts with a live run gets `409 host_busy`, with the host names and the id of the run that holds them.

The key `runner.max_parallel` is the most live runs. At the cap, a new run gets `409 runner_busy`. Pupitre keeps no queue. The person starts the run again later.

### Protected files

The node stops at start when a protected file is in a path that the sandbox reads. The protected files are the configuration file, the files of `_file` values and the folders of the store. Keep them in `/etc/pupitre`. Do not put them in `/usr` or in a path of `runner.sandbox_read_paths`.

### Cleanup

- After a run ends, the node deletes the oldest final runs above `runner.runs_keep`, with their rows. It then removes the run folder of each run that the store no longer holds.
- The private folder, the vault password file and the relay rows of a run go at the end of the run.
- At start, the node removes each private folder that is not the folder of an adopted run.
- At start and after each run, the node removes each entry in `/dev/shm` that no active run made. Mount `/dev/shm` with a small `size`.
- The node never removes the folder of a run that is `starting` or `running`.

The raw output of a run and the raw difference of a Check stay on the disk of the node until the cleanup. They can hold a secret. Only the operators of the node must read them.

## Post-quantum key exchange

The broker offers the SSH key exchange `mlkem768x25519-sha256` first. It joins ML-KEM-768 and X25519. A recorded session stays secret against a future quantum computer, if the host also has the method. The key `runner.ssh_kex_policy` has no default. You must set it. It has two values.

- `prefer`: the broker offers `mlkem768x25519-sha256` first. Then it offers `curve25519-sha256`, the same name with the suffix `@libssh.org`, `ecdh-sha2-nistp256` and `ecdh-sha2-nistp384`. A host without the first method gets a classical session.
- `require`: the broker offers only `mlkem768x25519-sha256`. A host without it fails with the reason `kex`. Ansible marks the host `unreachable`, and the message holds the reason.

These limits apply:

- OpenSSH has the method from version 9.9. A host with an older OpenSSH stays classical with `prefer` and fails with `require`.
- The stock `sshd` of Debian 12 and of Ubuntu 24.04 is such a host.
- The broker also needs the strict key exchange of OpenSSH. A host that does not send `kex-strict-s-v00@openssh.com` fails with the reason `connect`. OpenSSH 9.6 has it.
- The user authentication and the host keys stay classical. OpenSSH has no post-quantum user key.
- The seal of the vault password uses X25519. A quantum computer can open a copy of a sealed row later.
- The TLS clients of Pupitre (PostgreSQL, the PDP, the OTLP collector) use classical key exchanges only.
- A proxy that removes the method from the lists of both sides breaks the signature of the host. The reason is `host_key`.

The record of each run keeps the method of each host. The History tab shows it. The record keeps the first method of a host. A later classical key exchange replaces a post-quantum method, so a host never shows as post-quantum when one of its key exchanges was not.

To start with `prefer`, check each host. Run `ssh -vv <host> 2>&1 | grep mlkem` from a machine with OpenSSH 9.9 or later. Move to `require` when each host of the inventories has the method.

## Move a folder: `import-volume` and `export-volume`

These two commands work in the profile `postgres` only. With the block `storage.sqlite`, they stop with exit code 1. Each path is absolute.

```sh
pupitre import-volume --config /etc/pupitre/pupitre.hcl --from /srv/ansible
pupitre export-volume --config /etc/pupitre/pupitre.hcl --to /srv/ansible-export
```

- `import-volume` needs `storage.read_only = false`. It makes the store equal to a folder. To only create the files that the store never held, use the seed.
- `import-volume` reads the folder with the layout keys of `storage.volume`. In one transaction, it writes each file as a version of kind `import`. It also deletes each file that the folder lacks, as a version of kind `delete`. A failed import changes nothing.
- The import stops before it writes in four cases. The folder holds a file that is not regular. A file is above `limits.max_file_bytes`. A path has more than 1024 bytes. The folder has more files or bytes than `limits.max_volume_files` or `limits.max_volume_bytes` give. The message names the path.
- A regular file that breaks a rule of the safe subset is imported. It is refused in the store too, and the command prints a warning with its path.
- `export-volume` writes the current files to an empty folder, from one consistent state. It stops when the folder is not empty.
- Neither command moves runs or stored keys. Both can run while instances serve. An instance sees an import at its next poll.
- The commands read the `_env` and `_file` values of the block `storage` only.

There is no command that moves a folder between the profile `volume` and the profile `postgres` in one step. Use the folder as the exchange point. Use `import-volume` to go to `postgres`, and `export-volume` to return. The run state does not move.

## Backup

- Profile `volume`: copy the Ansible folder with your usual tool, and the key of the store. Pupitre makes the SQLite file in WAL mode. Stop Pupitre to copy the file, or use the backup API of SQLite. The folder `.history/` keeps the versions.
- Profile `postgres`: copy the database with your usual tool, and the key of the store.
- A backup holds the files and the run output in clear text. The vault files keep their values encrypted. The stored keys on the server are encrypted by the page. The vault password is never stored in clear.
- A store needs the same `storage.secret_key` that made it. Keep a copy of the key in a safe place.

## Upgrade

**The store of 0.1.0 is not read.** Version 0.1.1 changed the store. The base schema of the store has the version 3. A store of an earlier schema stops the start with a message that names the store and tells you to make a new one. Pupitre has no migration and no import tool for an earlier store.

To go from 0.1.0 to 0.1.1:

1. Keep your Ansible folder. It is a normal Ansible folder.
2. Make a new configuration file. The old keys are not valid. Run `pupitre print-reference --format hcl --profile volume` to get a complete file, and edit it.
3. Use a new SQLite file or an empty database. Do not point the new version at the old store.
4. Run `pupitre check-config`, then start the new version.

The 0.1.1 version removes the features of 0.1.0. [CHANGELOG.md](../CHANGELOG.md) lists them.

**Go from 0.1.1 to 0.1.2.** The store keeps its schema, so you keep the SQLite file or the database.

The configuration file changes. Add `storage.read_only`, give each key of the block `storage` its value, and rename `sslmode` and the block `tls`. The table of 6.34 in the [configuration part](06-configuration.md) lists each line.

To go from 0.1.1 to 0.1.2:

1. Rewrite the configuration file with the table of 6.34.
2. Move the configuration file and each file that a key names out of the data folder. The data folder is `storage.volume.path` (profile `volume`) or `storage.postgres.seed_path` (profile `postgres`). The files are each `_file` path, `runner.known_hosts_file`, `runner.ansible_playbook`, `runner.ansible_python` and each `ca_file`. A file inside the data folder stops the start. Then change the key that names it.
3. Profile `volume`: check the mount of the volume folder. With `read_only = false`, the user of `serve` must have the write right on the folder, or the start stops. `pupitre check-config` does not find this fault.
4. Profile `volume`: for a folder that Pupitre cannot write, set `read_only = true` and remove `history_keep`. Or make the folder writable for the user of `serve`.
5. Run `pupitre check-config`, then restart. The command `check-config` compares the paths as the file writes them. The start of `serve` compares them again after `realpath`. No check sees a bind mount of the data folder in a second place.

**Go from 0.1.2 to 0.1.3.** The store keeps its schema, so you keep the SQLite file or the database. Each 0.1.2 file has the key `server.base_path`, so each file stops the start of 0.1.3.

To go from 0.1.2 to 0.1.3:

1. Remove the line `base_path` from each configuration file.
2. Run `pupitre check-config` for each file.
3. Change the proxy and the binary in the same step. The binary of 0.1.2 needs the prefix in the path. The binary of 0.1.3 needs the path with no prefix. The section "Path prefixes" gives the examples.
4. With a prefix in the profile `postgres`, stop all old instances before the new instances start. The old instances need the prefix, and the new instances need none.
5. In the mode `authzen`, the edge reads the action document at `/.well-known/procurauth/actions` with no prefix. Change the path in the edge.

For a later upgrade in the same schema:

1. Download the new archive and check it against `SHA256SUMS`.
2. Replace the binary and restart the service. With `KillMode=process`, a run in progress continues and the new process adopts it.
3. In the profile `postgres`, upgrade the instances one at a time. Stop the runner node only when no run is live. When the lease moves, the new runner node marks the runs of the old node `lost`.

A store of a later schema stops the start with the message `the store is newer than this binary`. A SQLite file whose `application_id` is not `PUPI` stops the start.

## Find a problem

| Symptom | Cause and action |
| --- | --- |
| The start stops with an error that names a key | Read the key, the expected value and the value found. Run `pupitre check-config`. |
| `421 misdirected_request` | The `Host` header is not in `server.allowed_hosts`. Add the public name of the proxy. |
| `403 cross_site_request` | A request came from another origin. Check that the proxy keeps `Origin` and `Host` and sends one public name. |
| The start stops on `runner.secrets_dir` | The path is not on `tmpfs`, is below `/dev/shm`, has a mode other than 0700, or has more than 25 bytes. |
| The start stops on `runner.sandbox` | The kernel has no Landlock of ABI 6, or ansible-core is 2.21 or later. |
| The start stops on `runner.ansible_python` | The key is not the interpreter that `ansible-playbook --version` shows. |
| The start stops on `runner.cgroup` | The service manager gave no delegated subtree with `pids` and `memory`. Check `Delegate=yes`. |
| The start stops with `runner.work_dir: expected a folder of the user of the process, found the user 0` | The key names a mount point, which root owns. Name a sub-folder of the mount point. Pupitre makes it. Do the same for `runner.secrets_dir`. See "Run in a container". |
| `ansible-playbook` stops with `could not initialize the preferred locale` | The image has no files of the locale `C.utf8`. Add them below `/usr`. See "Run in a container". |
| `503 runner_unavailable` | `runner.enabled` is `false`, or no node holds the lease. |
| `409 host_busy` | A live run holds a host of this run. Wait for it, or stop it. |
| `409 runner_busy` | The count of live runs is at `runner.max_parallel`. Start the run again later. |
| `403 apply_disabled` | The mode is `open` and `runner.allow_apply_in_open_mode` is `false`. |
| `file_refused` | A file of the pair breaks a rule of the safe subset. Open the Rules page to read the rule. |
| A host is `unreachable` with the reason `host_key` | The key of the host is not in `runner.known_hosts_file` under its inventory host name, or the key changed. |
| A host is `unreachable` with the reason `kex` | `runner.ssh_kex_policy = "require"` and the host has no post-quantum method. |
| A host is `unreachable` with the reason `connect` | The host does not do the strict key exchange, or the port is not in `runner.ssh_ports`. |
| A host is `unreachable` with the reason `auth` | The page did not sign in time, or the host does not trust the key. Check `runner.ssh_sign_timeout`. |
| A run ends with `signer_lost` | The page closed or lost the network for `runner.signer_lost_grace`. Keep the page open during a run. |
| A run ends with `sealed_unreadable` or `inputs_expired` | The runner node restarted or moved before it opened the vault password. Start the run again. |
| A run ends with `record_not_authentic` | The MAC of the record is wrong. Check `storage.secret_key` and who writes the store. |
| A run ends `lost` with `process_gone` or `node_changed` | The child was gone after a restart, or the lease moved. The hosts can be in a half state. Check them. |
| A run is `failed` with the event `run.module_refused` | A task used a module that `playbooks.modules` does not list. Add the module to the configuration, or change the task. |
| The page cannot keep a key | The page is not in a secure context. Use HTTPS or `localhost`. |
| `store_over_limit` | The folder or the SQLite file is above a limit. Remove files, or change the limit. |
| The start stops on `storage.postgres.seed_path` | The folder is absent, is not a folder, holds no file, is above a limit, or holds a file that fails a check. The message names the path. Run `pupitre check-files`. |
| A write of a file gives `403 read_only_store` | `storage.read_only` is `true`. Set it to `false`, or change the file at its source. |
| The start stops with `is a read-only store and holds no file` | `storage.read_only` is `true` and the store has no file. Fill the store, or the folder, first. |
| The start stops on `storage.volume.path` with a write error | `storage.read_only` is `false` and the folder is not writable. Fix the mount, or set `true`. |
