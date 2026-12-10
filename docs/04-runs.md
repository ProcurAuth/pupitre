# Pupitre specification, part 4: runs

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 4. Runs

### 4.1 The roles of an instance

An instance is one process of `pupitre serve`. The runner node is the instance that starts the runs. Only the runner node starts `ansible-playbook`.

| Profile | Instances | Runner node |
|---|---|---|
| `volume` | One | The one instance, when `runner.enabled = true`. |
| `postgres` | One or more | The instance that holds the runner lease (4.7). |

In the profile `volume`, the one instance serves the page and the API. It is also the runner node. Section 6.12 gives the keys of the runner.

In the profile `postgres`, every instance serves the page and the API. An instance with `runner.execute = true` tries to take the runner lease. It tries again at each `runner.lease_ttl / 3`. While another node holds the lease, the instance serves and starts no run. The lease never stops an instance at start.

An instance with `runner.execute = false` never starts a run. It still accepts run requests (4.4) and writes them in the store (2.22).

With `runner.enabled = false`, or when no runner node holds the lease, `POST /api/runs` gives `503 runner_unavailable` (5.4). The check comes before each check of 4.4.

### 4.2 Check and Apply

A run has one mode: `check` or `apply`. The mode `check` adds `--check --diff` to the command line. The mode `apply` adds no such option.

- The two modes have no order and no link. An Apply never needs a Check, and a Check never gives a right to an Apply.
- A controller play is a normal play. It runs on the runner node in the sandbox (4.20) and holds no host (4.5).
- The values of the `vars_prompt` fields come from the run request (9.8). So Ansible never asks a question.

### 4.3 The run request

`POST /api/runs` (5.21) takes one JSON object. Section 5.21 gives the exact member names. No other member is valid.

| Item | Meaning |
|---|---|
| `inventory`, `playbook` | The inventory name and the playbook path of the pair. The instance has one volume (2.16). |
| `mode` | `check` or `apply`. |
| `hosts` | The selected hosts, in the order that the user sees. |
| `vars` | The Run variables: an ordered list of `{name, value}`. |
| `key` | The page key: `{type, public_key}` and its place (`page`, `this browser` or `server`). Absent when no selected host uses SSH (10.16). |
| Channel hash | The SHA-256 of the channel: 32 random bytes that the page holds (4.24). Absent when no selected host uses SSH (10.16). |
| Sealed inputs | The vault password, sealed in the page (4.9), with the id of the seal key. They are present when 10.18 says that the pair needs a vault password. |

The request holds no private key and no passphrase. The order of `hosts` is the order of `--limit` (4.16). The order of `vars` is the order of the keys of the JSON block (4.16).

### 4.4 The checks at the creation of a run

The server runs these checks in this order. The access layer asks its questions before the first check (3.13). Section 5.4 gives the status of each code.

1. **Shape and sizes.** The members and their types are valid, or the answer is `invalid_run_request`. The count of Run variables is at most `limits.max_run_vars`. The size of one value is at most `limits.max_run_value_bytes`. The variables file of 4.14 has at most `limits.max_run_vars_bytes` bytes, and both routes measure the same bytes. A count or a size above its limit gives `limit_exceeded` with the key. A value is never empty: the request omits a variable that has no value.
2. **Names and types.** Each Run variable name is a Run variable of the pair (10.12). It is not read-only (10.12). It is not a reserved name (9.10). The type of each value is the type of its Run variable. A name or a type that fails gives `invalid_run_request`.
3. **Template markers.** A text value has no `{{`, `{%` or `{#`. The rule holds also for a text in a list. A marker gives `invalid_run_request`. Section 4.14 gives the reason.
4. **Hosts.** The request has 1 or more hosts, each one time. Each host is a targeted host of the pair (10.10). The count is at most the ceiling `max_hosts` (3.11), or the answer is `ceiling_exceeded`. The count is also at most `runner.max_hosts`, or the answer is `limit_exceeded`. Another fault gives `invalid_run_request`.
5. **Refused files.** The used files (10.11) and the inventory files are not refused (2.7, part 9). A refused file gives `file_refused` with the list of the files.
6. **SSH users.** The SSH user of each SSH host resolves to one value (4.13). A fault gives `invalid_run_request`.
7. **SSH ports.** The port of each SSH host is in `runner.ssh_ports`. A port that is not in the list gives `invalid_run_request`. Two SSH hosts with the same address, port and user give `invalid_run_request` too, because they share one socket name (4.12).
8. **Run key.** The request has a key and a channel hash when a selected host uses SSH, and else it has neither. The type of the public key is in `runner.key_types`. For an RSA key, the size is at least `runner.key_rsa_min_bits`. A fault gives `invalid_run_request`.
9. **Seal key.** The id of the seal key is the id of the current seal key (4.7). Another id gives `seal_key_changed`. The page then fetches the seal key (5.24) and seals again.
10. **Vault password.** The presence of sealed inputs agrees with the need for a vault password (10.18). A fault gives `invalid_run_request`.
11. **Holds and cap.** One transaction checks the holds (4.5) and the cap (4.6), then inserts the run with the status `starting`. It gives `host_busy` or `runner_busy` when a check fails.

The instance that takes the request runs the checks with the files of the store at that time (2.11). Each error of a refusal names the member, the expected type or range, and the value.

### 4.5 Host locks

A run holds its hosts in two cases:

- The run is an Apply.
- The run is a Check, and the outline (10.8) of its pair has a task with `check_mode: false`. The helper computes this at the creation of the run (10.3). When the helper fails at the creation, the server refuses the run with `plan_failed` (10.20).

A plain Check holds nothing, and Pupitre never refuses it for a hold. A controller play gives no lock key.

Each SSH host (10.16) gives two lock keys:

- `name:<host>`, with the inventory host name.
- `addr:<address>:<port>`. The address is the value of `ansible_host`, or the host name when the inventory sets no `ansible_host`, in lower case. The port is the port of the host as 10.16 resolves it. `pupitre-core` resolves both from the outline.

A run that holds hosts gets `409 host_busy` when one of its keys is a key of a live run that holds hosts. The answer names each host and the id of the run that holds it. A key conflict is a conflict between the same name or the same address, also across two inventories.

No table stores the holds. The live runs and their lock keys in `run_hosts` give them (2.18, 2.20). The check and the insert of the run are one transaction (2.20). A hold ends when the run leaves the statuses `starting` and `running`.

### 4.6 The cap of live runs

A live run is a run with the status `starting` or `running`. The key `runner.max_parallel` (6.12) is the most live runs. The count covers every mode, also a plain Check.

At the cap, a new run gets `409 runner_busy` with the member `limit`. Pupitre keeps no list of runs that wait for a free slot. The user starts the run again later.

### 4.7 The runner loop and the lease

The runner node repeats these steps. It starts them at once after a run request that its own instance receives, and else at the poll period of the store (6.10). In the profile `volume`, this period is 5 seconds.

1. Read the Stop requests of its runs and send the signals (4.29).
2. Take each run with the status `starting` that has no member `node`, or that has the node id of this node and no file `<run>/pid`. Take them in the order of the run ids. The cap of 4.6 already bounds their count. A run with the `node` of another node waits for 4.32.
3. Start each run (4.8).
4. Follow each child (4.27).
5. Renew the lease at `runner.lease_ttl / 3`.

**The lease.** In the profile `postgres`, the lease `runner` names the runner node (2.21). Every write of the state of a run carries the `generation` of the lease. The store refuses a write with another `generation` (2.21). So a paused node that wakes after a takeover cannot write.

When a renew fails for `runner.lease_ttl`, the runner node stops each child (4.29). It writes a log event (6.30). Then it goes back to polling the lease as an instance that serves.

Before it starts a child or a helper, the runner node checks that its last good renew is younger than `runner.lease_ttl / 2`, by its monotonic clock. Else it starts nothing. A write that the store refuses with `Lost` or `Conflict` stops the child of that run at once (4.29).

The profile `volume` has no lease. The one instance is the runner node.

**The node id.** The runner node writes a UUID one time in `<runner.work_dir>/node-id` with the mode 0600. It keeps the same id after a restart.

**The seal key.** The runner node makes an X25519 key pair when it takes the lease (profile `postgres`) or at start (profile `volume`). It keeps the private key in memory only. The key id is the SHA-256 of the seal public key, as 64 lower-case hexadecimal characters. It gives the public key and the key id (2.21). `GET /api/seal-key` (5.24) returns them. A restart or a lease move loses the private key.

### 4.8 The start of a run

The runner node does these steps for a run with the status `starting`. A step that fails ends the run with the reason that the step names (4.28). No later step runs.

0. Claim the run. Write the member `node` with `update_run` from `starting` to `starting` (2.22). The write carries the holder and the generation of the lease (2.21). A refused write ends this start, with no other step.
1. Check the MAC of the run record (2.22). A record without a valid MAC ends the run `record_not_authentic`. A record whose `created_at` is older than the bound of the claim ends the run `inputs_expired`. The bound is `runner.input_ttl` in the profile `postgres`, and 2 minutes in the profile `volume`.
2. Open the sealed inputs, then delete them (4.9).
3. Read the files of the volume from the store (2.11) and keep the files of the run (4.10). Run the analysis again on these files (part 9). This step stops no run: step 5 checks the refused files.
4. Write the run copy with the effective `ansible.cfg` (4.10, 4.12), then the manifest (4.17). The run hash is then final. A fault of the folder `ansible.cfg` (4.12) ends the run `file_refused`. Another fault ends the run `snapshot_failed`.
5. Write `<run>/sandbox.json` (4.20) and `<run>/cgroup.json` (4.21). A leaf cgroup that the runner node cannot make ends the run `spawn_failed`. Run the helper on the run copy, in the phase `plan` of the sandbox (4.20, 10.20). Keep the run plan (2.26). Then check the refused files (below).
6. Check the Run variables again with the rules of 10.12. A fault ends the run `invalid_values`.
7. Check the pinned host key of each SSH host (4.22). A host without a pinned key ends the run `host_key_missing`.
8. Write the variables files (4.14) and the vault password file (4.15).
9. Start the signer and the broker, then the child (4.21). A run with no SSH host has no signer and no broker. A program that cannot start ends the run `spawn_failed`. A sandbox step that fails ends the run `sandbox_failed`.

**The refused files.** Step 5 ends with a check of the refused files of step 3 (2.7). With a run plan, a refused file that is a used file (10.11) or an inventory file of the run ends the run `file_refused`. Without a run plan, each refused file of step 3 ends the run `file_refused`. A failed plan stops no run by itself.

The status becomes `running` when the child has started. The runner node writes `<run>/pid` at once (4.21).

The runner node does not resolve the SSH users again. The signer signs only for the user of each host in the record (4.23). A host whose real user differs gets no signature, so the host becomes `unreachable`.

### 4.9 The sealed inputs of a run

The page seals the vault password to the seal key (4.7). Section 11.11 gives the format. The sealed blob travels in the run request.

The runner node opens sealed inputs only when the member `vault` of the run record is `true`. Sealed inputs for a run with `vault` equal to `false` end the run `sealed_unreadable`.

The runner node does these steps at the start of the run:

1. Make the AAD from the run record and the id of the current seal key of the runner node, as 11.11 says. The runner node never reads an AAD from the store. A blob with another key id ends the run `sealed_unreadable`.
2. Open the blob with the private seal key and the AAD.
3. Refuse a blob whose `epk` the runner node already opened with the current seal key. The runner node keeps the `epk` of each blob that it opened, in memory, for the life of the seal key. A known `epk` ends the run `sealed_unreadable`.
4. Delete the blob, in its row or in memory, before the child starts.
5. Remove the ASCII white space at the two ends of the password, as ansible-core does when it reads the file. Write the result to the vault password file (4.15).

| Fault | End reason (4.28) |
|---|---|
| Another seal key id, an AAD that does not match, or a blob that was opened before | `sealed_unreadable` |
| A blob older than `runner.input_ttl` (profile `postgres` only) | `inputs_expired` |
| No blob for a run that needs one | `inputs_expired` |
| A password of fewer than 8 bytes after step 5 | `secret_too_short` |

The runner node also deletes the blob when the run ends before the start, for any reason.

In the profile `volume`, the blob stays in memory and never reaches SQLite. In the profile `postgres`, the store holds the blob for at most `runner.input_ttl` (2.25). The blob is ciphertext. Only the holder of the private seal key that the page got can open it (7.12). The runner node opens each blob one time and deletes it when it opens it.

Pupitre never writes the vault password to the store in clear and never writes it to a log. The scrubber hides it (4.26).

### 4.10 The copy of the files of a run

The runner node makes one copy of the files that the run can read. The copy holds:

- each file of the volume, except the files of the other inventories and the refused files (2.7);
- the effective `ansible.cfg` (4.12).

The files of the other inventories are the files below `<inventories_dir>/` that are not below `<inventories_dir>/<inventory>/` (2.2). So the copy holds the used files of 10.11 and the vault files of the run. A refused file never reaches the copy. Step 5 of 4.8 checks that the run uses no refused file.

The copy holds no hidden file and no file of an excluded folder (6.10). It keeps the paths of the volume. The runner node writes the files with the mode 0400 and the folders with the mode 0500.

The run never reads the live volume. So a change of a file after the start has no effect on the run. The manifest records what the run read (4.17).

In the profile `volume`, the runner node reads the files from the folder on disk (2.16). In the profile `postgres`, it reads them from the rows (2.19). The rest of this part makes no difference between the two.

### 4.11 The folders of a run

```text
<runner.work_dir>/runs/<run id>/     the run folder, written <run> in this part
  copy/                              4.10, modes 0500 and 0400
    ansible.cfg                      4.12, the effective file
    ...                              the other files of the copy, at their paths in the volume
  callback_plugins/pupitre_events.py 4.25
  empty/                             4.12, an empty folder for the paths of the plugins
  manifest.json                      4.17
  sandbox.json                       4.20, the rules of the phases
  cgroup.json                        4.21
  ssh.json                           4.22, the hosts of the run for the broker
  plan/                              10.3, the folder of the helper, removed when the helper ends
  pid  broker.pid  signer.pid        4.21
  output.log  events.jsonl           4.27
  home/  tmp/
<private base>/<run id>/             4.18, the private folder, mode 0700, on tmpfs
  vars.json                          4.14
  pupitre.json                       4.14
  vault-pass                         4.15, only for a run with sealed inputs
  render/                            the value of pupitre_render_dir (9.10)
  ssh/                               the sockets of the broker (4.22)
```

The private base is the folder of `runner.secrets_dir` (6.12). It MUST be on `tmpfs` or `ramfs` and outside each path that a sandbox phase reads or writes. The runner node checks this at start (6.15). The path of a socket is `<runner.secrets_dir>/<run id>/ssh/<name>`, with a run id of 36 characters and a name of 40 (4.12). It MUST fit the 108 bytes of a Unix socket address, with its final zero byte. So `runner.secrets_dir` has 25 bytes or less (6.12).

The folder `render/` is empty at the start. A controller play writes there (4.20). The files can hold secrets, so the folder is in the private folder on `tmpfs`.

### 4.12 The effective `ansible.cfg`

The runner node starts from the `ansible.cfg` of the folder (2.2). It writes the forced options of the first table below. It also writes each row of the folder file whose option is in the table of permitted options. It writes no other row. The runner node writes the result as `copy/ansible.cfg` and gives its path in `ANSIBLE_CONFIG` (4.19).

A row of the folder file whose option is in neither table makes the file refused (rule `A17`). A row of a forced option is not a refusal, because Pupitre writes its own value (9.4).

**The folder file.** Pupitre reads the folder `ansible.cfg` as the INI reader of Python reads it. A line that starts with `[` opens a section. The line ends with `]`, and the name between the two has no `[` and no `]`. Pupitre refuses the section `DEFAULT`, because Python gives its rows to each other section. A file that breaks one of these rules is a refused file (2.7).

The page shows the forced options with a lock (10.17, 12.7). In the table, `<run>` is the run folder and `<private>` is the private folder (4.11).

| Section | Option | Value | Why |
|---|---|---|---|
| `[defaults]` | `inventory` | The inventory file of the copy | One inventory source |
| `[defaults]` | `host_key_checking` | `True` | The broker pins the host keys |
| `[defaults]` | `hash_behaviour` | `replace` | The page shows one winner for each value (10.13) |
| `[defaults]` | `retry_files_enabled` | `False` | No file outside the folders of the run |
| `[defaults]` | `callbacks_enabled` | `pupitre_events` | The events of 4.25 |
| `[defaults]` | `callback_plugins` | `<run>/callback_plugins` | Only the plugin of Pupitre loads |
| `[defaults]` | `collections_scan_sys_path` | `False` | No collection from a system folder |
| `[defaults]` | `collections_path` | `runner.collections_paths`, joined with `:`; else `<run>/empty` | Only the collections that the operator names |
| `[defaults]` | `roles_path` | The roles folder of the copy (2.2) | Only the roles of the copy |
| `[defaults]` | `private_key_file` | No row | The server holds no private key |
| `[defaults]` | `vault_password_file` | `<private>/vault-pass`; no row when the run has no sealed inputs | The vault password of 4.15 |
| `[defaults]` | `local_tmp` | `<run>/tmp` | The sandbox gives a right on this folder |
| `[defaults]` | `remote_tmp` | `$HOME/.ansible/tmp` | The shell expands `HOME`, so a controller play uses `<run>/home` |
| `[defaults]` | `log_path` | No row | No log file |
| `[defaults]` | `fact_caching` | `memory` | No cache file |
| `[defaults]` | `facts_modules` | `smart` | The facts come from the module `setup`, so the list of modules applies |
| `[defaults]` | `vars_plugins_enabled` | `host_group_vars` | No other vars plugin |
| `[defaults]` | `yaml_valid_extensions`, `force_valid_group_names`, `precedence` | No row | ansible-core reads the vars files, the group names and the order of the values as Pupitre reads them |
| `[defaults]` | `transport` | `ssh` | Each connection goes to the broker |
| `[defaults]` | `connection_password_file`, `become_password_file` | No row | No password file |
| `[defaults]` | `action_plugins`, `become_plugins`, `cache_plugins`, `cliconf_plugins`, `connection_plugins`, `doc_fragment_plugins`, `filter_plugins`, `httpapi_plugins`, `inventory_plugins`, `library`, `lookup_plugins`, `module_utils`, `netconf_plugins`, `strategy_plugins`, `terminal_plugins`, `test_plugins`, `vars_plugins` | `<run>/empty` | No plugin code from a default folder or from the run |
| `[ssh_connection]` | `ssh_args` | The fixed list below | The broker path and no agent |
| `[ssh_connection]` | `ssh_common_args`, `ssh_extra_args`, `scp_extra_args`, `sftp_extra_args` | Empty | No other argument for `ssh` |
| `[ssh_connection]` | `control_path` | Empty | The socket name is in `ssh_args` |
| `[ssh_connection]` | `control_path_dir` | `<private>/ssh` | The folder of the sockets |
| `[ssh_connection]` | `ssh_executable`, `scp_executable`, `sftp_executable` | `ssh`, `scp`, `sftp` | One client for each program |
| `[ssh_connection]` | `pkcs11_provider` | Empty | No smart card key |
| `[ssh_connection]` | `host_key_checking` | No row | The row of `[defaults]` applies |
| `[inventory]` | `enable_plugins` | `ini` for the hosts file `hosts` or `hosts.ini`. `yaml` for `hosts.yml` or `hosts.yaml` | One reader for each hosts file, the reader of Pupitre (2.2) |
| `[inventory]` | `unparsed_is_failed` | `True` | A hosts file that ansible-core cannot read fails the run |

**Permitted options.** An option is permitted only in two cases. It changes only the look of the output, or a play keyword or a host variable that part 9 permits has the same effect. The table names this keyword or this variable. A new option of ansible-core is not permitted until this table names it. A test reads the variables and the keywords from ansible-core 2.19, 2.20 and 2.21 (8.12).

| Section | Option | Same effect as |
|---|---|---|
| `[defaults]` | `forks` | None. The value is at most `runner.forks` (rule `A17`) |
| `[defaults]` | `remote_user` | The play keyword `remote_user`, or the variable `ansible_user` |
| `[defaults]` | `remote_port` | The variable `ansible_port` |
| `[defaults]`, `[ssh_connection]` | `timeout` | The variable `ansible_ssh_timeout` |
| `[defaults]`, `[connection]`, `[ssh_connection]` | `pipelining` | The variable `ansible_pipelining` |
| `[defaults]` | `gathering` | The play keyword `gather_facts` |
| `[defaults]` | `any_errors_fatal` | The play keyword `any_errors_fatal` |
| `[defaults]` | `interpreter_python` | The variable `ansible_python_interpreter` (7.13 item 41) |
| `[privilege_escalation]` | `become`, `become_method`, `become_user`, `become_flags` | The play keywords of the same names |
| `[diff]` | `always` | The play keyword `diff` |
| `[diff]` | `context` | The look of the output |
| `[defaults]` | `nocolor`, `nocows`, `deprecation_warnings`, `system_warnings` | The look of the output |
| `[colors]` | Each option | The look of the output |

**The variables of the forced options.** 9.5 refuses each variable that sets a forced option. The only exception is `ansible_remote_tmp`, because a value of the folder only moves the files of a task. A test reads the variables of each forced option from ansible-core (8.12).

**No row.** ansible-core reads an empty value of a `path` option as the folder of the file. So for an option with the value `No row`, the runner node writes no row. It also removes the row of the folder file. ansible-core then uses its default, which names no file. The page shows such an option with an empty value and a lock (10.17). An option that ansible-core reads from two rows has a line for each row in the table.

**The check of the written file.** The runner node reads the written file again with the reader of the folder file. When its rows differ from the rows that the runner node wrote, the run ends `file_refused` (4.8 step 4).

**The `ssh_args` value.** It is this list, on one line:

```text
-F /dev/null -o ControlMaster=no -o BatchMode=yes -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o UserKnownHostsFile=/dev/null -o GlobalKnownHostsFile=/dev/null -o StrictHostKeyChecking=yes -o PasswordAuthentication=no -o ForwardAgent=no -o ForwardX11=no -o ClearAllForwardings=yes -o ProxyCommand=false -o ControlPath=<private>/ssh/%C
```

`ssh` expands `%C` for each host: the SHA-1 hex of the machine name, the lower-case address, the port and the user. The broker computes the same name for each SSH host of the run, from the same four texts (4.13). It listens on the socket of that name. So the socket of a host is not a host variable. No host variable carries a socket path. A test proves that both sides compute the same name (8.12).

**`-F /dev/null`.** It makes `ssh`, `scp` and `sftp` read no configuration file. OpenSSH reads `~/.ssh/config` from the home folder of the passwd entry, not from `HOME`. It also reads `/etc/ssh/ssh_config`. Such a file could name a `ProxyCommand` or a forward. A `ProxyJump` in an SSH configuration file does not apply to a run, because the broker opens each connection.

**After a refusal of the broker.** `ssh` tries a direct connection. `IdentityAgent=none` and `ClearAllForwardings=yes` give it no agent and no forward. The values `/dev/null` give it no default key and no known hosts file. `ProxyCommand=false` gives it a program that always fails, so it opens no TCP connection, also with `runner.sandbox = "none"`. With `landlock`, the child also has no TCP right (4.20).

**The `remote_tmp` value.** ansible-core changes a `~` at the start of `remote_tmp` to `~<user>`. For the connection `local`, the user is the user of Pupitre. The shell then gives the home folder of the passwd entry, not `HOME`, and the sandbox gives no right there (4.20). The shell expands `$HOME` from the environment of the process. On the runner node, `HOME` is `<run>/home` (4.19). On a host, it is the home folder of the SSH user, as with the default of ansible-core.

**The option `forks`.** It is not a forced option, so the page shows no lock on it (10.17, 12.7). A value in the folder file applies when it is at most `runner.forks`. When the file has no `forks`, `runner.forks` applies. A value above `runner.forks` is not changed. It makes `ansible.cfg` a refused file (a rule of 9.3). So each run of the volume ends `file_refused` until a person fixes the file.

### 4.13 The SSH user of a host

`pupitre-core` resolves the SSH user of each SSH host (10.16). The value is the first of these that exists:

1. The inventory or vars value of `ansible_user`.
2. The `remote_user` of the play.
3. The `remote_user` of the effective `ansible.cfg`.

A run has one user for each host. Two users for one host, or no user, refuse the run at its creation with `invalid_run_request`. The analysis refuses a `remote_user` on a task (9.4).

The user list goes to the signer (4.23) and to the broker, which needs the user for the socket name (4.12). The run answer also gives it to the page (5.21), for the check of 11.9. The record keeps it in `users` (4.35).

### 4.14 The variables file

The runner node writes the Run variables as one JSON object to `<private>/vars.json`. The file holds the same JSON text as the JSON block of the display form (4.16), without the bash quotes. The runner node passes the file with `--extra-vars @<private>/vars.json`. When no Run variable has a value, there is no file and no argument.

The values have the types of the request. Pupitre converts no value. A Run variable has the precedence of `-e` in Ansible. The page marks a Run variable that a host layer also defines (10.13, 12.6).

**Why markers are refused.** Ansible templates the text values of extra variables when a playbook reads them. A text with `{{ lookup('pipe', 'id') }}` would run a program on the runner node, also in a Check. JSON has no tag that makes a text data. So Pupitre refuses each template marker in a typed text (4.4), and no such text reaches the file. A Run variable whose value in its file holds a marker is read-only and is not in the file (10.12).

**The Pupitre variables.** The three variables of 9.10 go in a second file, `<private>/pupitre.json`. The file is a canonical JSON object (2.9) with the names `pupitre_check`, `pupitre_run_id` and `pupitre_render_dir`. The runner node passes it with `--extra-vars @<private>/pupitre.json` just before the playbook path. The display form does not show this pair (4.16).

### 4.15 The vault password file

The file `<private>/vault-pass` holds the vault password. It has the mode 0600, it is not executable, and it is on `tmpfs`. The forced option `vault_password_file` names it (4.12). The runner node removes it at the end of the run (4.33).

The file exists only when the run has sealed inputs. The record keeps `vault` equal to `true` for such a run (4.35).

### 4.16 The command line and its display form

One function builds the argv and the display form of a run (4.2). The server calls it for the record. The page builds its preview with the same grammar. A shared file of test vectors checks both (8.12).

**The order of the display form.**

1. The program `ansible-playbook`. A Check has ` --check --diff` after it, on the same line.
2. `-i <inventory path>`: the path of the hosts file in the volume.
3. `--limit <hosts>`: the selected hosts, in the order of the request, with `,` and no space. The list is never empty and is never `all`.
4. The `-e` block with the JSON of the Run variables. A run with no value has no block.
5. The playbook path, on the last line.

**The layout.** One argument is on each line. Each line except the last ends with a space and a backslash. Each line after the first starts with two spaces. The last line has no backslash. The lines end with U+000A, and the text has no final line end. A long `--limit` stays on one line.

**The JSON block.**

- The first line is `  -e '{`. The last line is `  }' \`.
- Each key is on its own line, with 4 spaces of indent, in the form `"name": value`. A comma follows each key except the last. The inner lines have no backslash.
- The keys follow the order of the Run variables of the request.
- The types are exact: a text is a string, a toggle is `true` or `false`, a number is a number, a list is an array. A list or an object stays on its line.
- The separators are `, ` and `: `, as Python `json.dumps` writes them. Non-ASCII characters stay as they are. The escapes `\n`, `\"` and `\\` keep a newline, a double quote and a backslash inside one line.
- The block has no empty value. The request omits it (4.4).

**The bash quotes.** The block is inside single quotes. A single quote in a value is written `'\''`. A `$` stays literal. An argument that has a character outside `A-Z a-z 0-9 _ @ % + = : , . / -` is written in single quotes, with the same rule for a single quote.

**The round trip.** A POSIX shell turns the display form into the arguments of the run. `json.loads` of the argument of `-e` gives the Run variables.

**The zero-host form.** An empty `--limit` would run on every host, so the page never prints it. The page preview with no selected host replaces the line of `--limit` with the line `  select at least one host`. It adds `# ` before each line of the display form, one time. The form is a comment, so a paste runs nothing. The server never builds this form, because a run has 1 or more hosts (4.4).

Example of a Check:

```text
ansible-playbook --check --diff \
  -i inventories/production/hosts.yml \
  --limit web-01,web-02 \
  -e '{
    "app_image": "registry.example.test/app",
    "app_build": true,
    "app_settle_seconds": 90,
    "app_features": ["metrics", "traces"]
  }' \
  playbooks/app/update.yml
```

Example of the zero-host form of an Apply:

```text
# ansible-playbook \
#   -i inventories/production/hosts.yml \
#   select at least one host
#   -e '{
#     "app_build": true
#   }' \
#   playbooks/app/update.yml
```

**The argv.** The runner node starts the program `runner.ansible_playbook` with these arguments, as separate items and with no shell. The current folder of the child is `<run>/copy`, so the paths are the paths of the display form.

```text
ansible-playbook [--check --diff] -i <inventory path> --limit <hosts>
  [--extra-vars @<private>/vars.json] --extra-vars @<private>/pupitre.json <playbook path>
```

The argv differs from the display form in two points only. The file `--extra-vars @<private>/vars.json` takes the place of the inline `-e` block. The pair `--extra-vars @<private>/pupitre.json` stands before the playbook path (4.14).

The forced options are in the effective `ansible.cfg` and never on the command line (4.12). The arguments hold paths, flags and host names. They never hold a value of a Run variable, a password or a key.

The record keeps the display form in `command` (4.35). The page shows it as the command of the run (12.8).

### 4.17 The manifest and the hash of a run

The file `<run>/manifest.json` describes the run copy. It is a canonical JSON object (2.9) with these members:

| Member | Content |
|---|---|
| `format` | The integer 1. |
| `files` | An object. Each key is the path of a file of the copy. Each value is an object with the size in bytes and the SHA-256 of the file. |

The effective `ansible.cfg` is a file of the copy, so `files` holds its SHA-256. The manifest holds no secret and no file content. The store keeps the manifest in `run_manifests` (2.20).

The run hash is the text `sha256:` and the 64 lower-case hexadecimal characters of the SHA-256 of the canonical bytes of the manifest. The record keeps it in `run_hash` (4.35). The hash is the record of what ran. No rule of Pupitre depends on it.

The runner node writes the manifest one time, at step 4 of 4.8, after the effective `ansible.cfg`. So the run hash is final at step 4. The record keeps this hash, and an adoption (4.31) keeps it too.

### 4.18 The private folder

The runner node makes `<private base>/<run id>/` with the mode 0700 (4.11). Each file in it has the mode 0600.

- The files are `vars.json` (4.14), `pupitre.json` (4.14) and `vault-pass` (4.15).
- The folder `render/` is the value of `pupitre_render_dir`. The folder `ssh/` holds the sockets of the broker (4.22).
- No file holds a private SSH key. The page holds the key (11.1).
- The runner node removes the folder at the end of the run, for any status (4.33).

### 4.19 The environment of the child

The runner node clears the variables of the child, then sets exactly these variables:

| Variable | Value |
|---|---|
| `PATH` | `runner.path` |
| `HOME` | `<run>/home` |
| `TMPDIR` | `<run>/tmp` |
| `LANG`, `LC_ALL` | `C.UTF-8` |
| `ANSIBLE_CONFIG` | `<run>/copy/ansible.cfg` |
| `ANSIBLE_LOCAL_TEMP` | `<run>/tmp` |
| `PYTHONDONTWRITEBYTECODE` | `1` |
| `PYTHONSAFEPATH` | `1` |
| `PUPITRE_EVENTS_FILE` | `<run>/events.jsonl` |

The child gets no variable of the process of Pupitre, and no `SSH_AUTH_SOCK`. No variable holds a key or a password.

The helper gets the same variables, except `PUPITRE_EVENTS_FILE` and `PYTHONSAFEPATH`. The helper runs `python3 -I`, which already ignores the folder of the process. Its `HOME`, `TMPDIR`, `ANSIBLE_CONFIG` and `ANSIBLE_LOCAL_TEMP` name the folder `plan` of the run (10.3). So the command `sandbox-exec` knows the phase of the process: `main` with `PUPITRE_EVENTS_FILE`, `plan` without it (4.20).

### 4.20 The sandbox

The key `runner.sandbox` is `landlock` or `none` (6.12). With `landlock`, the Linux kernel enforces the sandbox of the child. Pupitre needs no root for it. The child and the helper have two phases: `main` and `plan`. The broker and the signer have the phases `ssh` and `signer` (4.22, 4.23).

The command `sandbox-exec` (6.26) reads `<run>/sandbox.json`. The file holds the rules of each phase, in the canonical form (2.9). With `none`, the command does the steps 0 to 4 only.

The command does these steps in this order, then it starts its program: `runner.ansible_playbook`, or `runner.ansible_python` for the helper. A step that fails ends the run `sandbox_failed`. For the helper, it fails the plan (10.20) and the run goes on.

0. Read `<run>/cgroup.json` (4.21). With `delegated`, join the leaf cgroup of the run. With `none`, set `PR_SET_CHILD_SUBREAPER`. This step comes before the rules of Landlock, so no rule names the file.
1. Start a new session with `setsid`.
2. Set the limit of core files to 0, so a crash writes no core file with a secret.
3. Set `no_new_privs`. A program with the set-user-id bit then gets no right, so `sudo` gives nothing.
4. Set `FD_CLOEXEC` on each descriptor above 2, with `close_range` when the kernel can do it. Landlock does not check a descriptor that is open before the rule set.
5. Apply a Landlock rule set of ABI 6 or later, fully enforced. A right that the kernel cannot enforce stops the step, so the sandbox is never a best effort.
6. Apply the seccomp filter below.

| Rule | Rights of Landlock |
|---|---|
| Read | `READ_FILE`, `READ_DIR` |
| Read and execute | `READ_FILE`, `READ_DIR`, `EXECUTE` |
| Read and write | `READ_FILE`, `READ_DIR`, `WRITE_FILE`, `TRUNCATE`, `MAKE_REG`, `MAKE_DIR`, `REMOVE_FILE`, `REMOVE_DIR` |
| Append | `WRITE_FILE` only |
| Files with no list | `READ_FILE`, `WRITE_FILE`, `TRUNCATE`, `MAKE_REG`, `REMOVE_FILE`, and no `READ_DIR` |

No phase of the child gets `MAKE_SOCK`, `MAKE_FIFO`, `MAKE_CHAR`, `MAKE_BLOCK`, `MAKE_SYM`, `REFER` or `IOCTL_DEV`. So a child makes no Unix socket, no named pipe and no symbolic link. Each start of ansible-core 2.21 makes a Unix socket below `TMPDIR`, so the sandbox accepts ansible-core 2.19 and 2.20 only (7.8). A hard link in the same folder works, because `MAKE_REG` permits it. Only the broker gets `MAKE_SOCK`, on its own folder (4.22).

| Rule | Phase `main` | Phase `plan` |
|---|---|---|
| Read and execute | `/usr`, `/bin`, `/sbin`, `/lib`, `/lib32`, `/lib64`, the paths of `runner.sandbox_read_paths` and of `runner.collections_paths` | The same |
| Read | The files of `/etc` below, `/proc`, `/dev/zero`, `/dev/random`, `/dev/urandom`, `<run>/copy`, `<run>/callback_plugins`, `<run>/empty`, and the files `vars.json`, `pupitre.json` and `vault-pass` of the private folder | The files of `/etc` below, `/proc`, `/dev/zero`, `/dev/random`, `/dev/urandom`, `<run>/copy`, `<run>/empty`, and the files `input.json`, `pupitre_plan.py` and `ansible.cfg` of `<run>/plan` |
| Read and write | `/dev/null`, `<run>/home`, `<run>/tmp`, and the folder `render` of the private folder | `/dev/null`, and the folders `home`, `tmp` and `out` of `<run>/plan` |
| Append | `<run>/events.jsonl` | None |
| Files with no list | `/dev/shm`: the shared queues of Ansible need it | None |
| TCP connect | None: the broker opens the SSH connections (4.22) | None |
| TCP bind | None | None |
| Scopes | Signals and abstract Unix sockets: only inside the sandbox | The same |

The files of `/etc` in reach are `passwd`, `group`, `nsswitch.conf`, `hosts`, `resolv.conf`, `gai.conf`, `localtime` and `ld.so.cache`, and the folder `ssl`. A symbolic link of `/etc` that points below `/usr` is readable, because the rule of `/usr` covers its target. A test with a real Ansible checks this list (8.12).

The dynamic programs of the child use `ld.so.cache` and `localtime`. The binary of Pupitre is static, so its processes need no folder of libraries.

Each process of Pupitre resolves a host name with the name lookup of its static glibc. This applies to the broker, the PDP, the OTLP collector and PostgreSQL. The lookup reads `nsswitch.conf`, `hosts`, `resolv.conf` and `gai.conf`. A word in a line `hosts` other than `files` and `dns` makes the process load a module of the host, as `mdns4_minimal` does. So the start stops when such a word can apply to a host of the configuration (6.15). The broker cannot load a module, because its phase of the sandbox has no rule on a folder of libraries.

A controller play (4.2) writes only in `pupitre_render_dir`, the folder `render`. The phase `main` gives no other write right than the table lists.

The plan phase is the helper (10.3). It reads the run copy and its own files. It opens no connection and reads no private file. It can execute the programs of the system folders, so the import of Ansible runs `/sbin/ldconfig`, which reads `/etc/ld.so.cache`.

**The seccomp filter.**

- It checks the architecture of each call: `AUDIT_ARCH_X86_64` or `AUDIT_ARCH_AARCH64`. It kills the process for another architecture and for a number with the bit of x32.
- It refuses with `EPERM` the calls that a playbook does not need. These are `ptrace`, `process_vm_readv`, `process_vm_writev`, `unshare`, `setns`, `mount`, `umount2`, `pivot_root`, `chroot`, `bpf`, `perf_event_open`, `userfaultfd`, `keyctl`, `add_key` and `request_key`. They also include `io_uring_setup`, `io_uring_enter`, `io_uring_register`, `kexec_load`, `kexec_file_load`, `init_module`, `finit_module`, `delete_module`, `open_by_handle_at`, `name_to_handle_at`, `pidfd_getfd` and `kcmp`.
- It refuses `clone3` with `ENOSYS`, so the C library uses `clone`. It refuses `clone` with a flag `CLONE_NEW*`. So a child makes no namespace.
- It refuses `listen` with `EPERM` in the phases `main`, `plan` and `signer`. Landlock of ABI 6 does not control `listen`, and a `listen` with no `bind` takes a free TCP port.
- It permits `socket` only with the arguments below, and it refuses each other call with `EAFNOSUPPORT`. It compares the type with no flag `SOCK_NONBLOCK` or `SOCK_CLOEXEC`.
  - `AF_UNIX`, in the phases `main` and `ssh` only.
  - `AF_INET` and `AF_INET6` with `SOCK_DGRAM` and the protocol 0 or `IPPROTO_UDP`, for the name resolution.
  - `AF_INET` and `AF_INET6` with `SOCK_STREAM` and the protocol 0 or `IPPROTO_TCP`. Landlock controls the connect and the bind of these sockets.
  - `AF_NETLINK` with the protocol `NETLINK_ROUTE`, which the name resolution uses.
- So a process makes no socket of MPTCP, SCTP, SMC, `AF_PACKET`, `AF_VSOCK` or `AF_ALG`. The TCP rules of Landlock apply only to TCP sockets. `socketpair` stays.

Each other file of the runner node is out of reach of the child. Examples are the configuration file, `storage.secret_key`, the files of `_file` values, the data of the store and the folders of the other runs. Each instance with `runner.enabled = true` checks at start, after `realpath`, that these files are outside each path of the tables above (6.15, C6). The output file of the child is open before the sandbox starts, so the child writes it with no rule.

Landlock of ABI 6 does not control `connect` on a Unix socket with a path. In the phase `main`, `ssh` connects to the sockets of the broker in this way. So the child can connect to each Unix socket with a path that the user of Pupitre can open. Rule 1 of the sockets of 4.22 protects the brokers of the other runs.

The runner node stops at start when `/run/user/<uid>/bus` or `/run/user/<uid>/systemd/private` exists (6.15). The command `sandbox-exec` checks the two paths again before each child and each helper. A path that exists then ends the run `sandbox_failed`, or fails the plan (10.20). Section 7.2 gives the rule for the other sockets of the user.

At start, the runner node makes a test rule set. A kernel with Landlock off, or with an ABI below 6, stops the start. The error gives the key `runner.sandbox`, the expected ABI and the ABI found (6.15). Linux 6.12 or later has ABI 6. A container runtime MUST permit the calls of Landlock and seccomp.

The sandbox does not cover these points (7.13):

- Landlock does not control UDP. A child can send data in DNS queries.
- A child can read each file of the paths of the tables. It can also read the files of `/proc` of the other processes of the user.
- A child of the phase `main` can connect to a Unix socket with a path.
- With `runner.cgroup = "none"`, the sandbox has no bound of processes and memory (4.21).

With `runner.sandbox = "none"`, the child has the rights of the user of Pupitre (7.8). The value gives a warning at each start (6.17).

### 4.21 The child process

- The command `sandbox-exec` starts a new session (4.20). So the child has a process group of its own, whose id is its pid. Its standard input is `/dev/null`. Its standard output and its standard error go to `<run>/output.log`, opened with `O_APPEND`.
- The runner node writes `<run>/pid` at once: a canonical object with `boot_id` (the text of `/proc/sys/kernel/random/boot_id`), `pid`, `phase` and `start_time` (field 22 of `/proc/<pid>/stat`).
- The runner node never kills the child when the process of Pupitre stops. A stop of Pupitre leaves the child alone (4.31).
- The runner node stops a child with `SIGTERM` to its process group. After `runner.cancel_grace`, it stops each process of the run, as below.

The key `runner.cgroup` is `delegated` or `none` (6.12). It gives the identity of the processes of a run, which a process cannot leave.

- With `delegated`, the service manager gives Pupitre a subtree of cgroup v2 that its user can write, for example with `Delegate=yes` of systemd. Pupitre needs no root. This section calls the subtree the base.
- The runner node makes one leaf cgroup for each run: `<base>/run-<run id>`. The leaf has `pids.max` equal to `runner.run_max_pids` and `memory.max` equal to `runner.run_max_memory`. It also sets `memory.swap.max` to 0 when the file exists.
- The runner node writes the identity of the run in `<run>/cgroup.json`, in the canonical form (2.9). It holds the mode `delegated` with the leaf, or the mode `none`.
- Each process of a run reads this file first: the child, the broker, the signer and the helper. This is step 0 of 4.20. With `delegated`, the process joins the leaf. A leaf that the runner node cannot make or join ends the run `spawn_failed`.
- The sandbox gives no write on `/sys/fs/cgroup`, so a process of the run cannot leave the leaf. A stop writes `cgroup.kill` of the leaf, so each process of the run ends, also a process that called `setsid`. The runner node kills and removes the leaf one time, at the end of the run.
- With `none`, each process of a run sets `PR_SET_CHILD_SUBREAPER`, so an orphan of the run stays below it. A stop first stops the tree of the child: the runner node sends `SIGSTOP` through pidfds, and searches again until no other descendant shows. Then it sends `SIGKILL` to each process of the tree and to the process group of the child. A process that leaves this tree can live after the end of the run (7.13).

At start, the runner node with `delegated` checks and prepares the base (6.15). It does these steps:

- It moves the process of Pupitre into the leaf `<base>/main`, because cgroup v2 refuses a controller in a cgroup that holds a process.
- It enables the controllers for the children of the base: it writes `+pids +memory` in `<base>/cgroup.subtree_control`.
- It removes the empty leaves `run-*` of earlier runs.
- It makes and removes a test leaf. The files `pids.max`, `memory.max` and `cgroup.kill` MUST exist in it.

After a restart, the base is the parent of the cgroup `main` of the process.

### 4.22 The broker

The runner node never gives a key to the child. The child gets no SSH agent and no TCP right (4.20). Pupitre opens the SSH connections of a run itself, in two processes of its own: the broker and the signer. The child reaches a host only through a socket of the broker. The broker runs each session on a connection that it opened itself.

```text
ansible-playbook -> ssh, scp, sftp -> <private>/ssh/<name> -> broker -> SSH connections -> host
  (sandbox, no TCP)                    (one socket for each host)   (no key)  (host key pinned)
                                                                     |
                                                                   signer (public key only, no network, no path)
                                                                     |
                                                                   runner node -> relay (4.24) -> page
```

**The two processes.**

1. The runner node starts its own binary with the commands `ssh-signer` and `ssh-broker` (6.26), in the cgroup of the run (4.21). It does this before the child. Each process applies the steps 0 to 6 of 4.20 to itself, with the rules of its phase. Each one also sets `PR_SET_DUMPABLE` to 0.
2. The runner node makes two socket pairs. The first pair joins the broker and the signer. The second pair joins the signer and the runner node (4.24). No path names a pair, so no other process can connect to it.
3. The runner node writes the input of the signer to its standard input, then it closes the pipe. The input holds the public key of the run, the user of each host (4.13) and the pinned host keys of each host. It holds no private key.
4. The broker reads the file `<run>/ssh.json`. For each SSH host, the file holds the index, the host name, the address, the port and the user. The index is the place of the host in `hosts`. The file also holds the run id, the public key of the run, the folder of the sockets and the cap of sessions. It holds the time of the end of `runner.run_timeout` and the values of `runner.ssh_connect_timeout`, `runner.ssh_sign_timeout`, `runner.ssh_ports`, `runner.ssh_kex_policy` and `runner.known_hosts_file`. It holds no secret.
5. The file is a canonical object (2.9) with `version` 1 and a closed schema. A member that the schema does not name stops the broker.
6. For each SSH host, the broker listens on `<private>/ssh/<name>`, with the mode 0600. The name is the `%C` name of 4.12. The broker writes `ready` and U+000A on its standard input, which is a socket pair of the runner node. The runner node starts the child only then. Two SSH hosts with one name stop the broker before it listens, and the run ends `spawn_failed`. Step 7 of 4.4 refuses such a run before.
7. When the child starts, the runner node writes its pid and its start time to the broker. It keeps the socket pair open for the messages `STATE` and `KEX` (4.24). The broker opens a pidfd of the child and compares the start time.
8. The runner node writes `<run>/broker.pid` and `<run>/signer.pid` in the form of `<run>/pid` (4.21), with the `phase` `ssh` and `signer`.

| Rule | Phase `ssh` (the broker) | Phase `signer` |
|---|---|---|
| Read | The files of `/etc` of 4.20, `/proc`, `/dev/urandom`, `runner.known_hosts_file` and `<run>/ssh.json` | None |
| Read and write, and `MAKE_SOCK` | The folder `ssh` of the private folder | None |
| TCP connect | The ports of `runner.ssh_ports` | None |
| TCP bind | None | None |
| `socket` | `AF_UNIX`, and the families of 4.20 | None: the signer uses only its socket pairs |

The child cannot read the memory of these processes or send them a signal. They are not dumpable, and the filter of the child refuses `ptrace`.

**The SSH connections.** The broker opens the connections of each host.

1. It opens a connection of a host at the first session of that host. It connects only to the address and the port of a host of the file.
2. The host key MUST be a key of a line of `runner.known_hosts_file` with the exact host name. The broker ignores a pattern, a hashed name, `@cert-authority` and `@revoked`. Another key stops the connection with the reason `host_key`. The broker offers only the host key algorithms of the pinned keys of the host. An RSA host key has 2048 to 8192 bits.
3. After this check, the broker authenticates as the user of the host (4.13) with the method `publickey` only. The signer gives the signature (4.23). The algorithm is `ssh-ed25519`, `ecdsa-sha2-nistp256`, `ecdsa-sha2-nistp384`, `rsa-sha2-512` or `rsa-sha2-256`, and never SHA-1.
4. `runner.ssh_connect_timeout` bounds the TCP connection and the key exchange. It also bounds each later key exchange of an open connection. The reason at the bound is `timeout`. `runner.ssh_sign_timeout` bounds the wait for one signature. A wait that reaches it gives the reason `auth`.
5. Each session is a channel of a connection of its host. One connection carries 8 sessions at one time at most, below the default `MaxSessions` of OpenSSH (10). For more sessions, the broker opens another connection to the same host, with the same checks. When a host refuses a channel, the broker tries the session one time on another connection.
6. The broker asks for no forward of an agent, of X11 or of a port. It accepts no channel that a host opens.
7. The broker requires the strict key exchange of OpenSSH: the names `kex-strict-c-v00` and `kex-strict-s-v00`, each with the suffix `@openssh.com`. The broker sends the first name. A host that does not send the second name gets the reason `connect`. The sequence numbers start again at each `SSH_MSG_NEWKEYS`.
8. The algorithms are closed lists. The key exchange methods are, in this order: `mlkem768x25519-sha256`, `curve25519-sha256`, the same name with the suffix `@libssh.org`, `ecdh-sha2-nistp256` and `ecdh-sha2-nistp384`. The connection uses the first method of the list of the broker that the host also has (RFC 4253, 7.1). The cipher is `chacha20-poly1305`, `aes256-gcm` or `aes128-gcm`, each with the suffix `@openssh.com`. The version line is `SSH-2.0-Pupitre`.
9. A host can start a key exchange at each time. The broker starts one after 1 GiB in one direction, or after 2^30 packets. Each key exchange checks again the host key against the pinned keys and the signature of the host.
10. From the `SSH_MSG_KEXINIT` of a host to its `SSH_MSG_NEWKEYS`, a message of the number 50 or more ends the connection (RFC 4253, 7.1). While a key exchange of the broker runs, the answers to the host wait as counts. A channel that the host opens then ends the connection.
11. Before the open confirmation of a channel, the host sends only the confirmation or the failure. After it, the host sends one `SSH_MSG_CHANNEL_EOF` at most, and no data after it. It sends one exit at most. Each other message ends the connection with its sessions. The data of a channel waits as bytes, so the memory stays below the window of the channel.

**The post-quantum method.** `mlkem768x25519-sha256` joins ML-KEM-768 (FIPS 203) and X25519. OpenSSH has it from version 9.9, and it is the first method of OpenSSH 10.0. With `runner.ssh_kex_policy = "require"` (6.12), the broker offers only this method. With `prefer`, it offers the full list of item 8.

1. For each key exchange, the broker makes a new ML-KEM-768 key pair and a new X25519 key pair. It sends the encapsulation key (1184 bytes), then the X25519 public key (32 bytes), in `SSH_MSG_KEX_ECDH_INIT`.
2. The host answers with the cipher text (1088 bytes), then its X25519 public key (32 bytes), in `SSH_MSG_KEX_ECDH_REPLY`. Another length ends the connection with the reason `connect`.
3. The broker decapsulates the cipher text and computes the X25519 secret. An X25519 secret of 32 zero bytes ends the connection with the reason `connect` (RFC 8731).
4. The shared secret K is the SHA-256 of the ML-KEM secret, then the X25519 secret. The exchange hash and the keys of the connection use K as a `string`, not as an `mpint`.
5. The broker overwrites the private keys and the two secrets after the key exchange.

A defect of the ML-KEM part leaves the X25519 part. So a session of this method is never weaker than a session of `curve25519-sha256`. The user authentication and the host key stay classical (7.13 item 40). The exchange hash holds the two lists of methods. So a proxy that removes the method from both lists breaks the signature of the host, and the reason is `host_key`.

**The method of each host.** After each key exchange, the broker sends `KEX` with the index of the host and the method to the runner node (4.24). The runner node keeps one method for each host in the member `kex` of the record (4.35). It keeps the first method of a host. A later classical method replaces a post-quantum method, so the record never shows a host as post-quantum when one of its key exchanges was not. The runner node writes the member at most one time each second while it changes, and at the end of the run (4.28).

**The state of the relay.** While the relay is `detached` (4.24), the broker opens no connection. A session that needs a connection waits in the broker. The open connections go on, because a key exchange needs no user authentication. With `done`, the broker accepts no new session, also on an open connection.

**The sockets.** The sockets serve the protocol of the shared connections of OpenSSH, version 4, as its master (the file `PROTOCOL.mux` of OpenSSH). `ssh`, `scp` and `sftp` of the child use it, with `ControlMaster=no` and the `ControlPath` of 4.12. The rules of a socket are:

1. A peer of the socket MUST be a process of the run. The broker gets a descriptor of the peer from the socket (`SO_PEERPIDFD`). So a pid that the kernel gives again cannot take the place of the peer. With `runner.cgroup = "delegated"`, the peer MUST be in the cgroup of the run. With `none`, the peer MUST descend from the child of the run. Another peer gets no answer, and the broker closes the connection.
2. The broker accepts the messages `MUX_MSG_HELLO`, `MUX_C_ALIVE_CHECK` and `MUX_C_NEW_SESSION`. A session gets a channel on the host of its socket. The channel has the command or the subsystem, the terminal and the variables of the request. The three descriptors of the request carry the data of the session.
3. `MUX_C_STOP_LISTENING` and `MUX_C_TERMINATE` close the connections of the host of the socket when their sessions end. The next session opens another connection with the same checks. So `meta: reset_connection` of Ansible works.
4. The broker refuses each other message. Examples are `MUX_C_OPEN_FWD`, `MUX_C_NEW_STDIO_FWD` and `MUX_C_PROXY`. It also refuses a session that asks for the forward of an agent or of X11. The answer is `MUX_S_PERMISSION_DENIED`, and the broker closes the connection.
5. A message has 262,144 bytes at most. A run has 2 x `runner.forks` sessions at one time at most, on all its hosts. Only a peer that passes rule 1 counts. Above this bound, the broker refuses the session.

A refusal or a failure gives the client one reason of the closed list `peer`, `request`, `host_key`, `connect`, `kex`, `auth`, `timeout` and `limit`. The reason `kex` means that the host has no method of the list of the broker. With `require`, it is a host without `mlkem768x25519-sha256`. `ssh` then tries a direct connection, and `ProxyCommand=false` ends it (4.12). So Ansible marks the host `unreachable`, and its message holds the reason. A log event holds the run, the host, the reason and a count, and never a key (6.30).

A module that starts `ssh` with its own `ControlPath`, or with `-S none`, reaches no host. An example is `ansible.posix.synchronize` with no `ssh_connection_multiplexing: true`. A host with another user than the user of the run has no socket, and its connection fails.

**What the code of a run can do.** It runs each command on each host of the run, as the user of the host and as root with `become`. It can read the private host key of a host of the run. From a host of the run, it reaches each machine that this host reaches. Section 7.13 lists these powers.

**What it cannot do.** It cannot read a key of the run: the server holds none. It cannot authenticate with the key of the run outside the run. The broker connects only to the hosts of its file and checks their pinned keys. The child has no TCP right. It cannot use a connection after the run: the broker ends when the child ends, or at the end of `runner.run_timeout`.

The runner node stops the broker and the signer when the child ends: `SIGTERM`, then `SIGKILL` after `runner.cancel_grace`. With `delegated`, `cgroup.kill` of the run also stops them (4.21).

The `ssh` client of the runner node MUST be OpenSSH 8.9 or later. The tests of 8.12 use these client versions of the protocol `PROTOCOL.mux`.

### 4.23 The signer

The signer holds no private key. Its input is the public key of the run, the user of each host (4.13) and the pinned host keys of each host. The signer is a process of its own, with the phase `signer` (4.20). It has `PR_SET_DUMPABLE` equal to 0. It uses its two socket pairs only. It has no path and no network.

The broker sends `SIGN` for each connection. The message holds the index of the host, the host key and the exchange hash. It also holds the signature of the host over the exchange hash and the data to sign. The signer checks each of these conditions:

1. The host key is a pinned key of the host of that index.
2. The signature of the host over the exchange hash is valid with that key.
3. The data is a `SSH_MSG_USERAUTH_REQUEST` of the method `publickey`, for the user of that host and the public key of the run. Its session identifier is the exchange hash (RFC 4252).
4. The signer did not ask for a signature for this exchange hash before.
5. The signature that the page returns is valid with the public key of the run. The signer checks it before it gives it to the broker.

After the checks 1 to 4, the signer sends `RELAY_SIGN` to the runner node (4.24). The runner node gives the request to the page. The page signs and returns the signature. The signer checks it (condition 5) and answers the broker with `SIGNATURE`. A refusal of the page comes back as `RELAY_REFUSED`, and the signer answers with `REFUSED`.

The signer asks for one signature for each exchange hash. The signer counts the signatures of each host. At `limits.max_signatures_per_host` (6.14) for a host, the signer refuses each other request for that host. The signer ends when the broker closes the socket pair.

A defect of the SSH code of the broker gives no key. It gives at most a request for a signature for an exchange hash that a pinned host key of the run signed. The page also checks each request (11.9).

The signer does not bind a signature to one machine. It checks the signature of a pinned host key over the exchange hash, and not the machine at the other end. The code of a run can read the private host key of a host of the run with `become`. A defect of the broker then lets the code ask for a signature for another machine with that key. So the key of the run opens each machine that trusts it, in the bounds of 7.13.

### 4.24 The relay between the signer and the page

The relay carries the sign requests from the signer to the page and the signatures back. The messages are these:

| Message | Direction | Members | Meaning |
|---|---|---|---|
| `READY` | Signer to broker | None | The signer has its input and serves the broker. |
| `SIGN` | Broker to signer | Index, host key, exchange hash, host signature, data | The broker asks for the signature of one user authentication. |
| `SIGNATURE` | Signer to broker | Signature blob | The signature that the signer checked. |
| `REFUSED` | Signer to broker | Reason | The signer or the page refuses the request. |
| `RELAY_SIGN` | Signer to runner node | `n`, `index`, `data` | The signer asks the page for a signature. |
| `RELAY_SIGNATURE` | Runner node to signer | `n`, `sig` | The page returns the signature. |
| `RELAY_REFUSED` | Runner node to signer | `n`, `reason` | The page refuses with a page refusal code (11.9). The runner node also refuses with `unknown_run` at the sign deadline, at a fault of the store, or for an index that is not valid. |
| `STATE` | Runner node to signer and to broker | `attached`, `detached` or `done` | The state of the relay. |
| `KEX` | Broker to runner node | `index`, `method` | The method of one key exchange of the host of that index (4.22). |

The messages from `READY` to `REFUSED` use the first socket pair. The `RELAY_*` messages use the second pair. `STATE` goes to the signer on the second pair and to the broker on its standard input. `KEX` goes from the broker to the runner node on the same standard input. A message has 65,536 bytes at most. The runner node inserts the sign requests of a run one at a time, in the order of `n`.

**The counter.** The value `n` is a counter of the run. The signer sets it from 1. The runner node refuses another value than the last value plus 1, and the relay ends. A reply is idempotent by `n`. A reply with an `n` that the runner node does not wait for is ignored.

**The channel.** The page that starts a run keeps 32 random bytes, the channel. The run record keeps only the SHA-256 of the channel, as `channel_hash` (4.35). The signer route (5.22) compares the channel with the hash in constant time. A wrong channel gets `403 wrong_channel`.

**The states.** The relay has the state `attached` when the last poll of the page is less than 40 s old. In the profile `postgres`, the time of the last poll is the column `relay_polled_at` (2.25). In the profile `volume`, the time is in memory. Else the relay has the state `detached`. When the run ends, the state is `done`. The runner node sends each change of state with `STATE`.

**The two profiles.**

- Profile `volume`: the relay is a channel in the memory of the process.
- Profile `postgres`: the relay is the rows of `sign_requests` (2.25). The instance of the page and the runner node poll them every 200 ms while the run is live. Each row has a MAC, and the instance of the page drops a row with a wrong MAC (2.25).

**The bounds.** The open requests are at most 2 x `runner.forks`. Above the bound, the signer refuses, and the broker gives the reason `limit`. Another tab can watch a run and stop it. Only the page that holds the channel signs (11.12).

The sign data of a request has at most 8,192 bytes. A larger request gets `limit`. The signer keeps at most 4 times 2 x `runner.forks` refusals that wait behind an open request. Above that, the signer ends.

**The loss of the page.** When the relay stays `detached` for `runner.signer_lost_grace`, the runner node stops the run as Stop does (4.29). The run ends `canceled` with the reason `signer_lost`. The page that reloads keeps the channel for its tab (11.12). It reconnects when the user gives the key again.

### 4.25 The callback plugin

The binary holds the callback plugin `pupitre_events`. The runner node writes it to `<run>/callback_plugins/pupitre_events.py`. The plugin writes one JSON object on each line of `PUPITRE_EVENTS_FILE`. It flushes each line. It works with ansible-core 2.19 and later (7.8).

| `kind` | Other members |
|---|---|
| `playbook_start` | `playbook` (the file name), `check` (`true` or `false`) |
| `play_start` | `play` (the name of the play) |
| `task_start` | `task` (the name of the task), `action` (the full name of the module), optional `step` (10.9), optional `argument_check` (`true`) |
| `host_result` | `host`, `task`, `status` (`ok`, `changed`, `failed`, `skipped` or `unreachable`), optional `diff`, optional `message`, optional `omitted`, optional `step` (10.9) |
| `stats` | `hosts`: for each host, the integers `changed`, `failed`, `ignored`, `ok`, `rescued`, `skipped` and `unreachable` |

Each line also has `v` with the value 1.

- `task` is the name that Ansible shows. For a task of a role, it has the prefix `<role> : `.
- `diff` is the text of the difference of the task, when the result has one. `message` is the message of a failed or unreachable result. A message that is a list or a dictionary is JSON text, and a text keeps its non-ASCII characters.
- A task with `no_log` gives no `diff` and no `message`.
- A text of `diff` or `message` above 16,384 bytes is absent, and the line has `omitted` equal to `true`. The plugin never cuts a text.

**The module check.** At the event `task_start`, the plugin writes `action`: the full name of the module of the task, as Ansible resolves it. The plugin uses `resolved_action`, else the action of the task. The permitted modules come from `playbooks.modules` (6.13). The analysis checks the lookups against `playbooks.lookups` (9.6). The runner node compares `action` with the list of modules.

For a module that is not in the list, the runner node stops the run at once with the reason `module_refused`. A task can start on a host before the stop, so this rule slows an attacker and does not stop one (7.13). The first refused task wins, also when the child ended before the read.

The strict reader can refuse a line `task_start`: the line is above `runner.max_event_bytes`, or it has a member that the table does not name. The plugin writes the member `kind` first, so each line starts with `{"kind":"<kind>"`. For a refused line, the runner node reads the kind at the start of the line. A refused line that starts with another kind than `task_start` stops nothing. Each other refused line stops the run with `module_refused`, because the runner node cannot read its module. The output says that the reader refused a line.

A refused line that holds the bytes `"kind":"task_start"` at any place also stops the run.

**The argument check.** ansible-core adds one task by itself before the tasks of a role whose argument specification has the entry point of the role. This task uses the module `ansible.builtin.validate_argument_spec`. The plugin writes `argument_check` equal to `true` only for this task. Each of these conditions is necessary:

1. The task has no origin: no file of the code holds it.
2. The action and the resolved action are `ansible.builtin.validate_argument_spec`, and the task is in a role.
3. The arguments are exactly `argument_spec`, `provided_arguments` and `validate_args_context`.
4. `validate_args_context` names the type `role`, the name and the folder of the role, and its entry point.
5. The name of the task, with no prefix of the role, is `Validating arguments against arg spec '<entry point>'`, with an optional suffix ` - <text>`.

The event of the argument check can have `step`, as each other event `task_start` (10.9).

The runner node permits the task of an event with `argument_check` when `action` is `ansible.builtin.validate_argument_spec`. It needs no entry in `playbooks.modules`. The mark permits no other module. A task of the code that calls this module has an origin, so it has no mark and needs the module in the list.

ansible-core 2.19 and later send `task_start` also for `meta`, for `include_tasks` and for a handler. The `action` of `copy` and of `ansible.legacy.copy` is `ansible.builtin.copy`. So `playbooks.modules` names `ansible.builtin.meta` for a playbook with `meta`, and `ansible.builtin.include_tasks` for a playbook with `include_tasks` (9.6).

### 4.26 The scrubber

Before it stores output bytes or an event line, the runner node replaces each copy of the vault password with the text `[secret]`. It does the same for the JSON string form of the password in the event lines. An event line can hold a value after two layers of escapes. A `diff` is JSON text, and the line writes it as a JSON string again. So the runner node also replaces the JSON form of the JSON form. It replaces the Python `repr` form of the password, and its JSON form, for a text that Python made with `str()`.

- The match is exact, on bytes. The password is the value after step 5 of 4.9, and it has 8 bytes or more.
- The `repr` form escapes each character that `str.isprintable()` refuses in `runner.ansible_python`. The runner node reads the list of these characters from this interpreter at start.
- Copies that overlap become one `[secret]`, so no part of the password stays. Copies that touch with no overlap become one `[secret]` each.
- The runner node saves its place in the output only at a byte that no copy of the password covers. So an adopted run scrubs again from a clean place (4.31).
- The runner node keeps the last bytes of each output chunk until the next chunk, so that a value across two chunks is also replaced.
- A run that the runner node adopts after a restart reads the password from `<private>/vault-pass` and uses the same forms (4.31).
- A task can print the password in another form, for example in base64. The scrubber does not find it.

The runner node never knows the values that Ansible decrypts from the vault files. So the scrubber cannot hide them. A task that could print such a value MUST use `no_log`. Section 7.13 lists this as not protected.

### 4.27 Output and events

The runner node reads `<run>/events.jsonl` while the child runs. It reads each line with the strict reader (2.10). It adds `seq` (1, 2, 3 and so on) and `t` (the time of the read), then it stores the line.

- A line that is not valid, or that is longer than `runner.max_event_bytes`, becomes `{"kind": "invalid", "length": <bytes>}`. Such a line can also stop the run (4.25).
- A line that starts with `{"kind":"stats"` has the bound `runner.max_hosts` x 512 + 65,536 bytes, in place of `runner.max_event_bytes`.
- The member `step` has the form of 10.9: 64 lower-case hexadecimal characters. Another value makes the line not valid. The runner node does not link the key to a step of the plan. The page does it (10.9).
- The runner node keeps its read offset in the file. A file that becomes shorter than this offset ends the read of the events, with one more event `{"kind": "invalid", "length": 0}`.
- When the child ends, the runner node notes the lengths of `output.log` and `events.jsonl`. It stores the bytes up to these lengths and no more.

The runner node adds the output and the events to the store in chunks of 65,536 bytes at most (2.23). It adds a chunk at most one time each second, and at the end of the run. It scrubs each chunk before it stores it (4.26).

- When the stored output of a run reaches `runner.max_log_bytes`, the runner node stores no more output. The record gets `output_truncated` equal to `true`. The full output stays in `<run>/output.log` on the runner node.
- When a run has `runner.max_events` events, the runner node stores no more events. The record gets `events_truncated` equal to `true`.
- The run goes on in both cases. The page shows each mark.

**The host states.** The states of a host in a run are `pending`, `running`, `ok`, `changed`, `failed`, `unreachable` and `skipped` (12.10 shows them). A live run shows `pending` for a host that has no result, and `running` for a host that has results. The `stats` event gives the final state: `failed` when the count `failed` is above 0, else `unreachable` when its count is above 0, else `changed`, else `ok`, else `skipped`. A final run with no event `stats` shows for each host the status of its last host result, else `pending`.

### 4.28 The end of a run

| Cause | Status | `reason` |
|---|---|---|
| The child ends with exit code 0, or an adopted child ends with a `stats` event and no host has `failed` or `unreachable` above 0 | `passed` | absent |
| The child ends with exit code 125 | `failed` | `sandbox_failed` |
| The child ends with exit code 126 or 127 | `failed` | `spawn_failed` |
| A signal ends the child. The record has no member `exit_code`. | `failed` | `exit_code` |
| The child ends with any other exit code | `failed` | `exit_code` |
| An adopted child ends with a `stats` event and a host has `failed` or `unreachable` above 0 | `failed` | `host_failed` |
| An adopted child ends with no `stats` event | `failed` | `lost_exit` |
| A check of the Run variables fails at the start of the run (4.8) | `failed` | `invalid_values` |
| The check of the refused files at the start finds a refused file of the run (4.8) | `failed` | `file_refused` |
| A host of the run has no pinned host key (4.8) | `failed` | `host_key_missing` |
| A task uses a module outside `playbooks.modules`, or the reader refuses a line `task_start` (4.25) | `failed` | `module_refused` |
| The runner node cannot open the sealed inputs: another seal key, an AAD that does not match, or a blob that was opened before (4.9) | `failed` | `sealed_unreadable` |
| The sealed inputs reached `runner.input_ttl` before the start of the run, or are absent (4.9), or the bound of the claim passed (4.8 step 1) | `failed` | `inputs_expired` |
| The vault password has fewer than 8 bytes (4.9) | `failed` | `secret_too_short` |
| The run copy or the manifest cannot be written (4.8) | `failed` | `snapshot_failed` |
| A program of the run cannot start: the child, the broker or the signer, or the cgroup of the run (4.21) | `failed` | `spawn_failed` |
| A step of the sandbox fails (4.20) | `failed` | `sandbox_failed` |
| The record of the run has no valid MAC (4.8) | `failed` | `record_not_authentic` |
| The run reaches `runner.run_timeout` (4.30) | `failed` | `timeout` |
| A person stops the run (4.29) | `canceled` | absent |
| The relay stays `detached` for `runner.signer_lost_grace` (4.24) | `canceled` | `signer_lost` |
| The runner node cannot find the child after a restart (4.31) | `lost` | `process_gone` |
| Another runner node held the run (4.32) | `lost` | `node_changed` |

The record also gets `exit_code` when the runner node knows it, `stats` from the event `stats`, the last value of `kex` (4.22), and `finished_at`.

### 4.29 Stop

`POST /api/runs/{r}/cancel` (5.23) stops a run. It asks for no confirmation. Any tab can stop a run, when the user has the action of the run mode, `run.check` or `run.apply` (3.9). The channel is not needed.

- A run with the status `starting` and no member `node` gets the status `canceled` at once, with a compare and set of its status. The runner node deletes its sealed inputs (4.9). The hold of the run ends (4.5).
- A run with the status `starting` and a member `node`, or with the status `running`, gets a Stop request in the store (2.22). The runner node reads it at its next step. It sends `SIGTERM` to the process group of the child, waits `runner.cancel_grace`, then sends `SIGKILL`. With `delegated`, it also writes `cgroup.kill` (4.21). The status then becomes `canceled`.
- A final run gives `409 run_finished`.

A Stop also stops the broker, the signer and the helper of the run. The playbook decides what a half run leaves on the hosts. Pupitre decides no rollback.

The runner node uses the same steps for the loss of the page (4.24). The status is then `canceled` with the reason `signer_lost`.

### 4.30 Timeout

A run that is `running` for longer than `runner.run_timeout` gets the steps of Stop (4.29), with the status `failed` and the reason `timeout`. The time starts when the status becomes `running`.

### 4.31 Adoption after a restart

At start, the runner node reads each run with its own node id and the status `running`, or the status `starting` and a file `<run>/pid`.

Before each other step, the runner node checks the MAC of the record (2.22). A record that does not read is a refusal too, so the start goes on with the other runs. On a refusal, the runner node adopts nothing of the run. It stops the child of `<run>/pid` when the child lives, then the broker, the signer and the cgroup of the run. The run ends `failed` with `record_not_authentic`.

1. Read `<run>/pid`, `/proc/<pid>/stat` and the boot id.
2. When the boot id and the start time are the same, the child is the same process. The runner node adopts it. It reads the output and the events from the offsets that the store holds. With `vault = true`, the scrubber reads the vault password from `<private>/vault-pass` (4.26). A `vault-pass` file that the runner node cannot read stops the child, and the run ends `lost` with the reason `process_gone`. The runner node adopts the broker and the signer of the run from `<run>/broker.pid` and `<run>/signer.pid`, with the same check.
3. Else, the run gets the status `lost` with the reason `process_gone`. The runner node stops the broker and the signer of the run when their start times match. With `delegated`, it also writes `cgroup.kill` of the cgroup of the run.

A folder below `<runner.work_dir>/runs` whose run the store does not give is not adopted. The runner node stops the child, the broker and the signer of the folder when their start times match. Then it removes the folder (4.33).

An adopted child is not a child of the process, so the runner node cannot read its exit code. It checks each second that the pid exists with the same start time. At the end, it reads the event `stats` (4.28).

**The relay after a restart.** The adopted signer lost its relay: the second socket pair belonged to the process that stopped. The open connections go on. Each new connection fails, and its host becomes `unreachable`. The runner node does not apply `runner.signer_lost_grace` to an adopted run. The run ends with its child or at `runner.run_timeout`.

**The method of each host after a restart.** The adopted broker also lost the pair of its standard input. The record keeps the methods that the runner node wrote before the restart. The record does not get the method of a later key exchange.

**The seal key after a restart.** The seal key is another key (4.7). A run that is still `starting` and has no file `<run>/pid` starts again from step 0 of 4.8 (4.7). Its sealed inputs do not open at step 2 (4.9). A blob of the earlier seal key ends the run `sealed_unreadable`. A blob that is gone ends the run `inputs_expired`, for example in the profile `volume`.

Adoption needs a child that lives after the stop of Pupitre. It needs the same machine and the same process namespace. The service manager MUST NOT kill the children, for example with `KillMode=process` of systemd. A restart of a container kills the children, and the runs become `lost`. Section 7.13 lists this limit.

### 4.32 A run of another node

The runner node holds the runner lease. A run with the status `starting` or `running` and another node id gets the status `lost` with the reason `node_changed`. It gets it `runner.lease_ttl` plus `runner.cancel_grace` after the take of the lease, not before. Until then its holds stay (4.5). The old node stops its children within this time when its clock and its process run (4.7).

Every write of the state of a run carries the `generation` of the lease. The store refuses a write of a node that does not hold the lease (2.21). A run that is `starting`, has no member `node` and has sealed inputs for the seal key of the old node ends `sealed_unreadable` (4.9). A run of another node whose record has no valid MAC ends `failed` with the reason `record_not_authentic`.

### 4.33 Cleanup

- After the end of each run, the runner node deletes the oldest final runs beyond `runner.runs_keep`, with their rows (2.22). It then removes the run folder of each run that the store no longer holds.
- The private folder, the vault password file and the relay rows of a run go at the end of the run (2.25).
- At start, the runner node removes each private folder that is not the folder of an adopted run. It also removes the folder `plan` of each run folder (10.3).
- At start and after each run, the runner node removes each entry of its user in `/dev/shm` that no active run made or changed. Such an entry has a change time before the start of each active run, and a process cannot set this time back. With no active run, each entry goes. An entry of the time when runs overlap stays until each run of that time ended (7.13).
- The runner node never removes a folder of a run with the status `starting` or `running`.

### 4.34 What the runner never does

- It starts only its own binary, with the commands `sandbox-exec`, `ssh-signer` and `ssh-broker` (4.16, 4.22). The command `sandbox-exec` then starts `runner.ansible_playbook`, or the helper with `runner.ansible_python` (10.3).
- It never starts a shell. It never puts a value on a command line: the JSON goes in a file (4.14).
- It never turns off the check of the host keys. It never gives the child an SSH agent, a key or a TCP right.
- It never opens a TCP connection for the child. The broker opens the connections of the hosts, and no other process of the run opens a TCP connection.
- It never writes a private key or a vault password to the store or to a log.
- It never runs a playbook from the live volume (4.10).
- It never decides a rollback. It never starts a run by itself.

### 4.35 The run record

A run record is a canonical object (2.9). No other member is valid. The times have the form `2026-12-01T10:00:00.000Z`. The member `mac` protects each part (2.22).

| Member | Type | Part | Meaning |
|---|---|---|---|
| `id` | Text | immutable | The run id (2.1). |
| `mode` | `check` or `apply` | immutable | The mode (4.2). |
| `volume` | Text | immutable | The id of the volume. |
| `inventory` | Text | immutable | The inventory name. |
| `playbook` | Text | immutable | The path of the playbook in the volume. |
| `inventory_path` | Text | immutable | The path of the hosts file in the volume. |
| `hosts` | List of texts | immutable | The selected hosts, in the order of the request. |
| `users` | Object | immutable | The SSH user of each SSH host, by host name (4.13). |
| `vars` | List of `{name, value}` | immutable | The Run variables of the request, in order (4.14). |
| `command` | Text | immutable | The display form of the command (4.16). |
| `options` | List of objects | immutable | The Ansible options in effect. Each has `section`, `key`, `value` and `source` (10.17). |
| `key` | Object | immutable | `{type, public_key, fingerprint, place}`. `public_key` is the type and the base64 key of OpenSSH, with one space and no comment. The server computes `fingerprint` from `public_key` (5.21). The place is `page`, `this browser` or `server`. Absent when no selected host uses SSH (10.16). |
| `channel_hash` | Text | immutable | The SHA-256 of the channel, as 64 lower-case hexadecimal characters (4.24). Absent when no selected host uses SSH (10.16). |
| `vault` | Boolean | immutable | `true` when the run had a vault password. |
| `created_at` | Time | immutable | The time of the creation. |
| `versions` | Object | immutable | The versions of ansible-core and of Pupitre, the hash of the callback plugin, and the value of `runner.sandbox`. `versions` has the members `ansible`, `pupitre`, `callback` and `sandbox`. |
| `status` | Text | state | A status of 4.36. |
| `reason` | Text | state | A reason of 4.28. Absent when the table gives none. |
| `run_hash` | Text | state | The run hash (4.17). Set at the start of the child. |
| `exit_code` | Integer | state | The exit code, when known. |
| `stats` | Object | state | The counts of the event `stats` for each host. |
| `kex` | Object | state | The key exchange method of each SSH host, by host name (4.22). A value is a method of the list of 4.22. A host that the broker did not reach has no entry. Absent while no host has an entry. |
| `started_at` | Time | state | The time when the status became `running`. |
| `finished_at` | Time | state | The time of the end of the run. |
| `node` | Text | state | The id of the runner node that started the run. |
| `output_truncated` | Boolean | state | `true` after the bound of 4.27. Absent else. |
| `events_truncated` | Boolean | state | `true` after the bound of 4.27. Absent else. |
| `mac` | Text | none | 128 lower-case hexadecimal characters: the MAC of the immutable part, then the MAC of the state part (2.22). It is in neither MAC input. |

No member holds a name of a person, a secret value, the vault password, a passphrase, a private key or a signature. A record that has a member outside the table is not valid.

History needs only the record and the events. The record keeps the options and the values of a run, and it keeps no file content. The manifest keeps hashes only (4.17).

### 4.36 Status transitions

| From | To | When |
|---|---|---|
| none | `starting` | The creation passes the checks of 4.4 and the run is inserted. |
| `starting` | `running` | The runner node has started the child (4.8). |
| `starting` | `failed` | A step of 4.8 fails, or the inputs are unreadable or expired (4.9). |
| `starting` | `canceled` | A person stops the run before the start of the child (4.29). |
| `running` | `passed` | The run ends with no failure (4.28). |
| `running` | `failed` | The child ends with an exit code other than 0, a task is refused, the time ends, or an adopted child shows a failure (4.28). The record of a run of another node has no valid MAC (4.32). |
| `running` | `canceled` | A person stops the run, or the page is lost (4.24, 4.29). |
| `starting` | `lost` | The run has a member `node` of another node, and the grace of 4.32 ended. The run can also be lost when its `vault-pass` file is unreadable at adoption (4.31). |
| `running` | `lost` | The child is gone after a restart, or another node held the run (4.31, 4.32). |

No other transition is valid. The statuses `passed`, `failed`, `canceled` and `lost` are final. The store refuses another change (2.22). A run with the status `starting` waits for a runner node, and Stop ends it. A record that fails its MAC at the start moves from `starting` to `failed`.

### 4.37 The interface in the code

The crate `pupitre-runner` gives the server these items. The code of `crates/pupitre-runner/src/lib.rs` gives the exact signatures.

| Item | Role |
|---|---|
| `start_executor(settings, store, wake)` | Run the checks of 7.8, take the runner lease, adopt the runs, and start the loop of 4.7. It gives a `RunnerHandle`. |
| `Wake::wake()` | Tell the loop that a run is `starting` or that a Stop waits. The server keeps a copy of `Wake`. |
| `RunnerHandle::stop(grace)` | Stop the loop. It leaves the children alone (4.21). |
| `ProcessControl` | The trait of the process steps: spawn, probe, signal. A test uses a fake. |
| `write_run_copy(store, record, dir)` | Write the run copy and the manifest (4.10, 4.17). It gives the `RunHash`. |
| `sandbox_exec(rules, program, args)` | The steps of 4.20 in the current process, then the start of the program in its place. The command `sandbox-exec` calls it. |
| `Broker`, `Signer` | The SSH broker of one run (4.22): its sockets, its connections and their sessions. The signer: the checks and the relay (4.23). The commands `ssh-broker` and `ssh-signer` run them. |
| `Relay` | The trait of the relay between the runner node and the page (4.24). It has two forms: `MemoryRelay` and `PgRelay`. |
