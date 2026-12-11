# Pupitre specification, part 2: the Ansible folder and the storage

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 2. The Ansible folder and the storage

### 2.1 Names and ids

Each name is a text of ASCII characters. A name that breaks its rule is an error with the name, the rule and the value. Pupitre never changes a name to make it fit.

| Name | Rule | Example |
|---|---|---|
| Volume id | `^[a-z0-9][a-z0-9-]{0,62}$` (the label of the block `storage.volume`, 6.10) | `ops` |
| Inventory name | `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$` (the name of its folder) | `production` |
| Host name | `^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$`. It is not `all` or `ungrouped`. | `web-01.example.test` |
| Group name | `^[A-Za-z0-9_][A-Za-z0-9_-]{0,99}$` | `web_servers` |
| Path segment | `^[A-Za-z0-9_][A-Za-z0-9_.+@=-]{0,127}$` | `main.yml` |
| Stored-key name | `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$` | `deploy-key` |
| Run id | A UUID version 7 in the form `8-4-4-4-12`, lower-case hexadecimal | `0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42` |

Ansible reserves the host names `all` and `ungrouped`. The groups `all` and `ungrouped` exist in each inventory, and a file can name them. A host name or a group name MUST NOT end in `.yml`, `.yaml` or `.json`. ansible-core then reads another vars file for it.

A path is the name of a file in the volume. It is relative to the root of the volume. It holds segments that are joined by `/`.

- Each segment matches the rule of a path segment. So no segment is empty, `.` or `..`, and no segment starts with `.`.
- A path has 1 to `limits.max_file_depth` segments (6.14).
- A path has 1024 bytes at most.
- A path never starts or ends with `/`.

A name that starts with `.` is not a name of the folder model. Pupitre ignores such a file or folder (2.2).

A host name is the name that the hosts file gives (`inventory_hostname`). It is also the name of the file `host_vars/<host name>.yml` that the page makes (2.14). The limit of 100 characters keeps this file name inside the rule of a path segment.

Part 3 gives the node path and its escape rules (3.8). The ids of this table are the ids that part 3 uses for the nodes.

A free text of a version (2.15) never holds a control character, except U+000A where its rule permits it. It also never holds a format character: a character of the Unicode category Cf. A bidirectional control, for example U+202E, can change the order of a text on the page, so that a person reads another text.

### 2.2 The layout of an Ansible folder

The volume is a tree of files. These files are the Ansible folder. The keys that name its places are in 6.10.

```text
<volume>/
  ansible.cfg                          settings of the folder
  <inventories_dir>/<inventory>/       one folder for each inventory
      hosts.yml | hosts.yaml | hosts | hosts.ini
      group_vars/                      files or folders of files
      host_vars/                       files or folders of files
  <playbooks_dir>/**                   playbooks, in any folder below
  roles/<role>/**                      roles
  templates/**                         templates
  <each path of excluded_dirs>/        never listed, never read, never copied
  .history/<path>/<n>.bin              versions (2.16, profile volume only)
```

- `ansible.cfg` is at the root of the volume.
- An inventory is one folder under `storage.volume.inventories_dir`. It holds one hosts file: `hosts.yml`, `hosts.yaml`, `hosts` or `hosts.ini`. An inventory with no hosts file has no host and no group.
- An inventory with more than one hosts file is refused (2.7). Each of its hosts files is a refused file.
- `group_vars` and `host_vars` of an inventory hold a file for each group or host, or a folder of files for each group or host. The file has the name of the group or the host, with the extension `.yml`, `.yaml` or `.json`, or with no extension. A file name that does not end in `.yml`, `.yaml` or `.json` is the full name of a group or a host, for example `web-01.example.test`.
- A folder below `group_vars/<group>/` or `host_vars/<host>/` whose name has an extension holds no vars file of the owner. ansible-core does not read it.
- A playbook is a YAML file under `storage.volume.playbooks_dir`. The page shows the same playbooks under each inventory.
- Roles, templates and the other files are in the folders of the volume as the author puts them. Pupitre reads `requirements.yml` and never installs a collection or a role from it.
- Pupitre ignores each name that starts with `.`, in each folder, for example `.git` and `.history`. It never lists such a file and never copies it into a run (4.10).
- Pupitre never lists, reads or copies a path of `storage.volume.excluded_dirs`. A read or a write of such a path gives `not_found` (5.4).
- The profile `postgres` holds the same paths as rows (2.19). It does not hold `.history/`.

Some folders hold code that runs on the runner node. These are `library`, `module_utils`, `doc_fragments` and `collections`. Each folder with a name that ends with `_plugins` is also one. The forced plugin paths of 4.12 do not stop ansible-core. It loads them from a playbook folder or a role. Part 9 refuses these folders (9.11).

A file `*.py` below the playbooks folder is also code. ansible-core runs a local task in the folder of its playbook. So Python imports such a file. Part 9 refuses it (9.11).

### 2.3 The classes of a file

Pupitre gives each file one class from its content and its path. The class is one of the closed list `inventory`, `group_vars`, `host_vars`, `playbook`, `role`, `template`, `vault`, `ansible_cfg`, `other`. Pupitre tests the rows of this table in this order, and the first row that matches gives the class.

| Class | Path rule | Note |
|---|---|---|
| `vault` | Any path. The file starts with `$ANSIBLE_VAULT` and holds only ASCII bytes. | The content decides (2.6). |
| `ansible_cfg` | `ansible.cfg` at the root | An INI file |
| `inventory` | `<inventories_dir>/<inventory>/<hosts file name>` (2.2) | YAML for `hosts.yml` and `hosts.yaml`, INI for `hosts` and `hosts.ini` |
| `group_vars` | `<inventories_dir>/<inventory>/group_vars/**` | YAML |
| `host_vars` | `<inventories_dir>/<inventory>/host_vars/**` | YAML |
| `playbook` | A file `*.yml` or `*.yaml` under `<playbooks_dir>/` | A list of plays |
| `template` | `templates/**`, and `roles/<role>/templates/**` | A Jinja template. Pupitre does not parse it. |
| `role` | `roles/<role>/**` | Tasks, handlers, defaults, vars, meta and files of a role |
| `other` | Each other file | Pupitre reads it as text and does not parse it. |

The class drives the node of a request (3.10), the analysis (9.2) and the edit rules (2.13). A value edit works only on a file of the classes `inventory`, `group_vars`, `host_vars`, `playbook`, `role` and `ansible_cfg`.

A YAML file is a file of one of these kinds:

- a hosts file with the name `hosts.yml` or `hosts.yaml`;
- a file directly in `group_vars` or `host_vars`, with each name;
- a file of a folder below `group_vars` or `host_vars`, with the extension `.yml`, `.yaml` or `.json`, or with none;
- a file of the class `playbook` with the extension `.yml` or `.yaml`, or of the class `role` with the extension `.yml`, `.yaml` or `.json`.

The reader of 2.5 reads each YAML file.

### 2.4 The text of a file

Each file that Pupitre reads or writes is a text:

- UTF-8 with no byte order mark and no U+0000. A line ends with U+000A. A U+000D gives an error.
- A YAML file ends with U+000A. A JSON text (2.5) and the empty text can end with no U+000A.
- No character of U+0080 to U+009F, no U+2028 and no U+2029. A reader of YAML 1.1 reads U+0085, U+2028 and U+2029 as a line end, so two parsers could read two trees.
- No character of the category Cf, as in a free text (2.1). A bidirectional control can show a reader of a difference another text than the text that runs.
- No other control character: U+0001 to U+001F other than U+0009 and U+000A, and U+007F. Also no U+FFFE and no U+FFFF. A parser of YAML refuses them too.
- 0 to `limits.max_file_bytes` bytes (6.14).
- The reader of 2.5 refuses the same characters in a decoded scalar. An example is the escape `"\e"` in a quoted scalar.

A file that is not a text under these rules is not valid. A file of the volume that is not a text is a refused file (2.7). A write or a create of such a text gives `invalid_file` (5.4).

### 2.5 The YAML reader

`pupitre-core` holds a strict YAML reader. It reads the events of a YAML crate at an exact version (8.9) and applies the rules below to them. It reads each YAML file at each scan, each write, each create and each start of a run.

The reader reads a text as JSON first, then as YAML, as ansible-core does: `from_yaml` of ansible-core calls `json.loads` first. So the text `1e3` alone is a float. In a JSON text, the reader refuses the name of an object that starts with `__ansible_`, for example `__ansible_unsafe`, `__ansible_vault` or `__ansible_type`. The decoder of Ansible turns such an object into a special value. The reader also refuses NaN, Infinity, a repeated name and an integer above 127 bits in a JSON text.

It refuses these texts, with the file, the line and the reason:

- A text that breaks a rule of 2.4.
- More than one document, a directive (`%YAML`, `%TAG`) or a document end marker `...`. One `---` at the start is permitted.
- An anchor (`&`), an alias (`*`) or a merge key (`<<`). The plain scalars `=` and `<<` in each other place too.
- A tag other than `!vault` and `!unsafe`. A tag of the form `!!python/...` is refused. `!vault` applies to a scalar only (2.6). `!unsafe` applies to a scalar only, so `!unsafe` on a sequence or a mapping is refused.
- A quoted or block scalar under `!unsafe` that would read as a number, a boolean, a null or a date. The parser of ansible-core gives such a scalar the type of a plain scalar, so `!unsafe "5"` is the integer 5.
- A `!` that tag characters and a comma follow, when the text holds `[` or `{`. The event crate has a defect there. This rule also refuses a quoted text such as `"Done!, ok"` in such a file.
- A complex key (`?`), a key that is not a scalar, and a key that occurs two times in one mapping. Keys that Python reads as one key are a duplicate, for example `1`, `1.0`, `true` and `0x1`.
- A key that is a date, a time or NaN.
- An integer above 127 bits, and a date that Python cannot build.
- A tab in the indentation.
- A depth above `limits.max_yaml_depth` (6.14), with the reason `depth`. The depth is the number of levels of sequences and mappings inside each other. A scalar at the top has the depth 0.

The reader keeps a scalar under `!unsafe` as a text. It gives the type of a plain scalar with the rules of YAML 1.1 of PyYAML 6, as Ansible does. For example, `yes` is a boolean and `0644` is an octal integer. In a YAML text, `0o14`, `1e3` and `y` are texts, as in `mode: 0o14`. The reader keeps the line and the byte span of each node, for the messages and for the value edit (2.13).

Ansible reads the same text with its own parser. A difference of the two parsers can make the analysis read another tree than Ansible. So the analysis slows an attacker and does not stop one (7.13).

### 2.6 Vault values and vault files

A scalar with the tag `!vault` is a vault value. A file that starts with `$ANSIBLE_VAULT` and holds only ASCII bytes is a vault file. Both are opaque. A file that starts with `$ANSIBLE_VAULT` and holds another byte is refused (`F5`), because ansible-core reads it as plain text.

- Pupitre never decrypts a vault text. It never writes a vault text into a log.
- The page shows `hidden` in place of a vault value and in place of the text of a vault file.
- A value edit (2.13) on a vault value gives `edit_unsupported`.
- A whole-file write of a vault file is permitted as raw text only. The user gives the new text, and Pupitre does not change it.
- A run copies the vault files (4.10). Ansible opens them with the vault password of the run (4.15).
- A vault value counts in the analysis as a value that has no known text. Part 9 gives the rule (9.9).

### 2.7 Refused files

A refused file is a file that breaks a rule of the closed list below. Pupitre never ignores a refused file in silence. The tree lists it in red with its problems (9.12).

- A symbolic link, a device or another file that is not a regular file. A regular file with a link count above 1.
- A path that leaves the volume, for example through `..`, an absolute path or a link.
- A file above `limits.max_file_bytes` (6.14).
- A name outside 2.1, and a path with more than `limits.max_file_depth` segments.
- A text that fails 2.4 or 2.5.
- A file in a folder that part 9 refuses (9.11), and a file that fails a rule of part 9 (9.3).
- An inventory with more than one hosts file.
- Two names for one group or one host in `group_vars` or `host_vars`, for example `web` and `web.yml`. Each of the two is refused.
- A folder of `group_vars` or `host_vars` whose name ends in `.yml`, `.yaml` or `.json`. ansible-core reads it for the name without the extension.

A refused file blocks Check and Apply for each pair whose used files (10.11) or inventory files include it. It does not block the other pairs.

In the profile `postgres`, the store keeps bytes only. So a stored file is never a link, a device or a file with a link count above 1.

Pupitre keeps the last good model of the folder for the page, with a stale mark on a file that became refused. A run never uses this model. The runner reads the bytes again at the start of the run (4.8).

### 2.8 The etag of a file

The etag of a file is the SHA-256 of its raw bytes. Its text form has 64 lower-case hexadecimal characters. In HTTP, it is a strong entity tag: `ETag: "<64 hex>"` (5.5).

Pupitre makes no canonical form for YAML, INI or `ansible.cfg`. A comment, a blank line or a quote style changes the etag. Two files with the same bytes have the same etag. An etag compares two states of one path only.

Each profile computes the etag from the bytes that it holds. The profile `postgres` never takes the column `etag` of a row as its etag (2.19).

### 2.9 The canonical form

Each run record and each manifest has exactly one byte form. So has each file that part 4 writes for a run in this form, and the object of the AAD (11.11). The writer of `pupitre-core` makes these forms. The page has its own writer for the AAD. One file of test vectors checks both writers (8.12). These are the rules:

1. The text is UTF-8 with no byte order mark. It ends with one U+000A.
2. A value is an object, an array, a string, an integer, `true` or `false`. A canonical text has no `null` and no number with a fraction or an exponent.
3. The members of an object are in the byte order of their names. A name occurs one time.
4. An object with members writes `{`, a line end, each member on its own line, then `}`. An array with items writes `[`, a line end, each item on its own line, then `]`. An empty object is `{}`. An empty array is `[]`.
5. Each line of a member or an item starts with two spaces for each level of depth. A member writes the name, `: `, and the value. A comma ends each member and each item except the last.
6. An integer is from -9007199254740991 to 9007199254740991 (2^53-1). It has decimal digits and no zero at the start, except the integer `0`. A negative integer has one `-` before its digits.
7. A string writes `"`, the characters, `"`. The escapes are `\"`, `\\`, `\b`, `\f`, `\n`, `\r` and `\t`. Each other character below U+0020 is `\u00xx` with lower-case digits. Each other character stays as it is, also `/` and U+007F.

The Run variables of a record and of a run request are an ordered list of `{name, value}`, not an object. So their order stays (4.35). The order of a list is the order of its items. The rules above sort only the members of an object.

Example, a part of a run record:

```json
{
  "mode": "check",
  "vars": [
    {
      "name": "app_port",
      "value": 8080
    },
    {
      "name": "app_name",
      "value": "demo"
    }
  ]
}
```

### 2.10 The strict JSON reader

The strict reader of `pupitre-core` reads each request body of the API and each run record. It refuses:

- a text that is not UTF-8, a byte order mark, and a text after the value;
- `null`, a number with a fraction, an exponent or a zero at the start, and an integer outside the range of 2.9;
- a name that occurs two times in one object;
- an escape that is not valid, and a `\u` escape of a lone surrogate;
- a depth above 16 levels of objects and arrays;
- a text above the byte bound that the caller gives.

A refusal gives the byte offset and the reason. The reader never repairs a text.

### 2.11 The two store contracts

The crate `pupitre-store` defines two traits. Each trait has one implementation for each profile. The profile selects the two implementations at start, and an enum dispatches the calls. Each method is async, and its future is `Send`. A store keeps bytes and metadata. It does not parse a file: the model of the folder does it (2.17).

`FileStore` keeps the files of the volume.

| Group | Methods |
|---|---|
| Files | `load`, `poll`, `get`, `put`, `edit`, `create_files`, `holds_no_file` |
| Versions | `history`, `version` |
| Transfer | `import_volume`, `export_volume`, `seed_file`, `seed_files` (2.29) |

`load` gives each current file with its path, bytes and etag, and the marks of this state. `poll(marks)` gives the files that changed since the marks. In the profile `volume`, the marks are the signatures of the rescan (2.17). In the profile `postgres`, the marks are the last change number (2.19). A poll never misses a write that ended before the poll started.

`RunStore` keeps the run state.

| Group | Methods |
|---|---|
| Runs | `create_run`, `get_run`, `list_runs`, `update_run`, `prune_runs`, `request_stop`, `read_stop_requests` |
| Hosts and manifests | `list_run_hosts`, `put_manifest`, `get_manifest` |
| Output and events | `append_output`, `read_output`, `append_events`, `read_events` |
| Plans and outlines | `put_plan`, `get_plan`, `put_outline`, `get_outline` |
| Lease | `acquire_lease`, `renew_lease`, `release_lease`, `read_seal_key` |
| Stored keys | `list_keys`, `get_key`, `put_key`, `delete_key` |
| Inputs and relay | `take_inputs`, `delete_inputs`, `purge_inputs`, `put_sign_request`, `next_sign_request`, `put_sign_reply`, `take_sign_reply`, `mark_relay_poll`, `read_relay_poll` |

With `storage.read_only = true`, each method of `FileStore` that writes gives `ReadOnly` before it touches the store (2.32). These are `put`, `edit`, `create_files`, `import_volume`, `seed_file` and `seed_files`.

The code of `crates/pupitre-store/src/` gives the exact signatures. This part gives their rules. In the profile `volume`, the methods of the group Inputs and relay act on memory only (2.25).

### 2.12 The write of a whole file

A write replaces the bytes of one file. It carries one precondition (5.5):

| Precondition | HTTP form | Rule |
|---|---|---|
| Etag | `If-Match: "<etag>"` | The current file has this etag. Else the write gives `conflict` with the current etag. |
| Create | `If-None-Match: *` | The path has no file. Else the write gives `already_exists`. |

The check and the write are one step: two writers with the same etag cannot both succeed. The second gets `conflict`, and Pupitre loses no data. A request with no precondition gives `precondition_required` (5.4).

The steps of a write are:

1. Check the path against 2.1 and 2.2, the limits of 2.30 and the text rules of 2.4. A failure gives the code that 5.15 names for it.
2. Take the lock of the path and check the precondition.
3. Run the analysis of part 9 on the new bytes. The result is part of the answer.
4. If the path has no version, or the head version has another etag, store the current bytes as a version of kind `external` (2.15).
5. Store the new bytes as a version of kind `save` or `create` (2.15).
6. Write the file.

A write that makes a file refused is permitted. A person must be able to fix a file in steps. The answer gives `refused` and the problems (5.15, 9.12). A text that breaks 2.4 is not valid, so such a write gives `invalid_file`.

In the profile `volume`, step 6 has this order:

1. Write a temporary file in the same folder, with `O_EXCL`.
2. Give it the mode of the file that it replaces, with `fchmod`. A new file gets the mode 0640, and a new folder gets 0750.
3. Call `fsync` on the temporary file.
4. Call `rename` to the final name.
5. Call `fsync` on the folder.

Pupitre never calls `fsync` again after an error. If `rename` fails, for example because the file is a single-file bind mount, the write fails with `store_unavailable` and the file keeps its bytes. Pupitre refuses a file with a link count above 1, because `rename` would leave its other name with the old bytes.

In the profile `postgres`, steps 4 to 6 are one transaction (2.19).

### 2.13 The edit of one value

A value edit changes one value of a file and nothing else. The page makes it when the user leaves a field (5.16). The request gives a target, the new value, the expected old value and the etag that the page read. The target has one of these closed forms:

- a key path in a YAML file;
- a host variable in an INI inventory;
- a group variable in an INI inventory;
- a section and a key in `ansible.cfg`;
- a new host in a group of the hosts file.

Part 10 chooses the target file of a value (10.14). This section gives the write.

**The compare and set.** An edit does not fail when another writer changed another value of the same file. These are the steps:

1. Take the lock of the path. The profile `volume` uses a mutex of the process. The profile `postgres` locks the row with `SELECT ... FOR UPDATE`.
2. Read the file and compute its etag.
3. If the request has no etag, or its etag is not the etag of the file, parse the file. Read the current value at the target. If it equals the new value, the edit gives `unchanged` and writes nothing. If it differs from the expected old value, the edit gives `conflict` with the current value and the current etag. An absent `expected` means that the target had no value.
4. If the current value equals the new value, the edit gives `unchanged` and writes nothing. So a retry of the same edit writes nothing.
5. Splice the value (below), then verify the result (below).
6. Write the file with the steps 4 to 6 of 2.12. The edit stores a version of kind `edit`.
7. Give the new etag and the new value in the answer.

A whole-file write uses only the preconditions of 2.12. It has no compare and set of one value.

**Splice rules.** A splice writes the new bytes of the value into the bytes of the file. Everything outside the changed span stays byte for byte, with its comments. A host name that the file already has gives `already_exists`. Each form that this table does not name gives `edit_unsupported` with a `reason`.

| File | Edit | Method |
|---|---|---|
| YAML | The value exists and is a scalar | Replace the byte span of the scalar. Keep its style (plain, single quote or double quote) when the new text fits. Else use double quotes with escapes. |
| YAML | The value exists and is a list or a map | Replace the span of the node with the block style at the same indent. Refuse if a comment is inside the span. Comments before and after the span stay. |
| YAML | The key is absent and the parent is a block map | Insert `key: value` after the last entry of the parent, at the same indent and before the blank lines at the end. Keep the end of the file. |
| YAML | The file is absent | Make the file with one key. The target has one segment. The file has no `---` line. |
| YAML | The file has no node: only `---`, comments and blank lines | Add `key: value` at the end of the file, at indent 0. The target has one segment. |
| YAML | The value of the parent key is the empty flow map `{}` | Replace `{}` with a block map that holds `key: value`, one indent level below the parent key. This is the only flow map that the splice changes. |
| YAML | The parent is another flow map, or the file has more than one document, or the key is complex | Refuse. |
| YAML | The value is a vault value or holds a template marker | Refuse (2.6). |
| INI inventory | A host variable `k=v` on a host line | Replace the value token. If the variable is absent, add the pair at the end of the host line. |
| INI inventory | A group variable in `[group:vars]` | Replace the value, or add `k=v` after the last line of the section. If the section is absent, add it at the end of the file. |
| YAML inventory | A new host in a group | Insert `<name>:` under the key `hosts` of the group. Make the key `hosts` when it is absent. Make the group under `all.children` when it is absent. |
| INI inventory | A new host in a group | Add the line `<name>` at the end of the section `[<group>]`. Add the section at the end of the file when it is absent. |
| INI inventory | The value text | Write the text so that Ansible reads the same type. Quote a text that holds a space or `#`. Refuse a list or a map. |
| `ansible.cfg` | `key = value` in `[section]` | Replace the text after `=`, with the spacing and the comment at the end of the line. If the key is absent, add the line after the last key of the section. If the section is absent, add it at the end. |
| `ansible.cfg` | A value on continuation lines | Refuse. |

**Types.** Pupitre writes the type of the new value, in the type that its source has (10.13). It never converts a text to a number or a boolean. A text that YAML 1.1 reads as another type is quoted. Examples are `yes`, `0644` and `1e3`. Pupitre refuses a template marker (`{{`, `{%` or `{#`) in a typed value before the splice, with `invalid_file`.

**Verification.** After each splice, Pupitre does these checks on the new bytes:

1. Parse them again with the strict reader (2.5).
2. Compare the tree before the splice with the tree after it. Each node MUST be equal, except the target. The target MUST equal the new value in the Ansible types.
3. Compare the bytes before the span and after the span with the same bytes of the file before the splice. They MUST be equal.

A difference gives no write and `edit_unsupported` with a `reason`. So a hole in the table of the splice rules cannot damage a file.

### 2.14 The creation of files

One request creates 1 or more files, all or none (5.17). The number of files in one request has a fixed cap (7.10).

- A path that exists gives `already_exists`. A path that breaks 2.1 or 2.2 gives `invalid_file`. A path above `limits.max_file_depth` gives `limit_exceeded` (2.30).
- Pupitre makes the folders of a new path as it needs them.
- The analysis of part 9 runs on each new file. The answer gives `refused` and the problems, as in 2.12.
- An upload gives text files only (2.4). The page sends text and never binary.
- The version of each new file has the kind `create`.

The New menu of the page (12.15) sends this text for a file that it makes. Each line ends with U+000A.

- A new vars file of a host is the line `---`.
- A new playbook is four lines: `---`, `- name: <name>`, `  hosts: all` and `  tasks: []`. `<name>` is the file name without its extension.
- A new hosts file is three lines: `---`, `all:` and `  hosts: {}`.

In the profile `postgres`, one transaction writes all the files. In the profile `volume`, Pupitre writes the files one by one as 2.12 says. If a write fails, Pupitre removes the files that it made. A crash in the middle can leave some files. The next rescan then reports them as external changes (2.17).

### 2.15 The versions of a file

Each write and each edit stores a version of the file. A version has the bytes that the write gives, and this metadata:

| Member | Rule |
|---|---|
| `etag` | The etag of the bytes (2.8). A version of kind `delete` has none. |
| `kind` | One of `create`, `save`, `edit`, `delete`, `external`, `import`. |
| `saved_at` | The time of the instance, in UTC, to the millisecond. |

The kinds mean:

- `create`: the first version of a new file (2.14). The seed of 2.29 also writes it.
- `save`: a whole-file write (2.12).
- `edit`: the edit of one value (2.13).
- `delete`: the removal of a file. Only `import-volume` makes it (2.29).
- `external`: the bytes of a file that Pupitre did not write.
- `import`: a file that `import-volume` wrote (2.29).

The head version is the version with the highest number. Before a write, Pupitre compares the etag of the head version with the etag of the file. If they differ, or if the path has no version, it first stores a version of kind `external` with the current bytes. So the bytes that a write replaces are always in the history.

Each path has its own numbers, from 1, with no gap. A write makes the next number. A later create of a deleted path gets the next number. After a write, Pupitre keeps the newest `storage.volume.history_keep` versions of the path (6.10) and removes the others.

Versions have no author. No route reads a version. An operator reads versions in the store to recover a file.

### 2.16 Profile `volume`: the folder on disk

In the profile `volume`, the files are the files of the folder `storage.volume.path`. Pupitre reads them as they are and makes no symbolic link.

| Pupitre does | Rule |
|---|---|
| Read | Each regular file whose name fits 2.1, within the limits of 2.30 |
| Write | With `storage.read_only = false`: an edited file, a created file, `.history/` and the probe file of the start, which Pupitre removes at once. Nothing else. With `true`: nothing (2.32). |
| Ignore | Each name that starts with `.` (2.2) |
| Refuse | The files of 2.7. They are in the tree in red. |
| Exclude | Each path of `storage.volume.excluded_dirs`. A write into it is refused. |

The versions of 2.15 are files in the volume:

```text
.history/<path>/<n>.bin          the bytes of the version
.history/<path>/<n>.meta.json    the metadata, in the canonical form (2.9)
```

`<n>` has 10 digits with zeros at the start, for example `0000000012`. A name of another form in `.history/` is ignored. Pupitre makes the folders of `.history/` with the mode 0750 and the files with the mode 0640. The author of a Git repository can add `.history/` to its ignore file.

These rules apply to the process:

- With `storage.read_only = false`, Pupitre makes a write probe after it takes the two locks below, and before it removes the leftover files. It creates the file `.<16 hex>.tmp` in the root with `O_CREAT | O_EXCL | O_NOFOLLOW` and the mode 0600, writes 16 bytes, calls `fsync` and removes the file. A fault stops the start with a message that names the key `storage.volume.path` and the cause. So a read-only mount with `storage.read_only = false` stops at start, not at the first write.
- With `storage.read_only = false`, Pupitre then removes the leftover temporary files `.<16 hex>.tmp` of a crashed write. A bound can stop the removal (6.30). A crash between the creation and the removal of the probe file leaves a file that this removal finds at the next start.
- With `storage.read_only = true`, Pupitre makes no probe and no removal, and it never makes `.history/` (2.32).
- At start, Pupitre takes an exclusive `flock`, with no wait, on the root folder of the volume. It takes another one on the file `<storage.sqlite.path>.lock`. It keeps both until the process ends. This holds with `storage.read_only = true` too: a `flock` needs no write right. A lock that it cannot take stops the start with a message that names the key. A file system with no `flock` also stops the start.
- Pupitre opens each path with `openat` and `O_NOFOLLOW` on each segment. A symbolic link is an error. A path never holds `..`, because each segment matches 2.1.
- The volume MUST be a folder mount. A single-file bind mount is refused at start, because `rename` cannot replace it (6.15).
- Pupitre writes no lock file, no `.pupitre/` folder and no other file into the volume, except the probe file of the start.
- The SQLite file is outside the volume (2.18).

### 2.17 Profile `volume`: the rescan and the external changes

A person can change the folder outside Pupitre, for example with `git pull`. Pupitre finds the changes with a rescan at the period `storage.volume.rescan_interval` (6.10).

- The rescan walks the folder with `openat` and `O_NOFOLLOW`. It reads the signature of each file: device, inode, size, and the two change times of the file. The signature is a hint only.
- A file with a new signature is read again. Pupitre computes its SHA-256 and parses it with the rules of 2.4 and 2.5. A change of the bytes makes a new etag.
- A file that is new, changed or removed changes the model. The volume has a counter `revision`. It grows at each change, and the page reads it (5.9). The rescan writes a log event for each change (6.30).
- A changed file that became refused stays in the model with its last good content and a stale mark (2.7). A new file that is refused is in the tree and not in the model of values.
- A rescan writes no version. The next write to the path stores the external version (2.15).
- A rescan that finds more files or more bytes than a limit of 2.30 keeps the last good model and writes a log event. A write then gives `store_over_limit`.
- A write of Pupitre updates the model at once. The next rescan finds no change for that file.

### 2.18 Profile `volume`: the run state in SQLite

In the profile `volume`, a SQLite file at `storage.sqlite.path` holds the run state. The file is outside the volume, on a local disk. A network file system is not supported, because WAL needs shared memory.

The file follows these rules:

- Pupitre opens it with `journal_mode = WAL`, `synchronous = FULL`, `trusted_schema = OFF`, `foreign_keys = ON` and `auto_vacuum = INCREMENTAL`.
- The file has the mode 0600. The folder of the file must exist.
- `application_id` is the four bytes `PUPI`. `user_version` is the store schema (2.28).
- All tables are `STRICT`. A time is an integer of microseconds since the epoch. A boolean is 0 or 1 with a `CHECK`.
- One writer connection and two reader connections serve the process. The writer starts each transaction with `BEGIN IMMEDIATE`.
- After a prune of runs, Pupitre calls `incremental_vacuum` and `wal_checkpoint(TRUNCATE)`.
- When the file reaches `storage.sqlite.max_bytes` (6.10), `create_run` fails with `store_over_limit`. Pupitre never removes a run to make room.

```sql
CREATE TABLE pupitre_meta (
  singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
  store_schema INTEGER NOT NULL CHECK (store_schema > 0),
  key_check TEXT NOT NULL CHECK (length(key_check) = 64)
) STRICT;

-- One row for each run. `record` holds the canonical bytes of the run record (2.22).
-- `scope` is '<volume>/<inventory>'. `holds` is 1 for a run that holds its hosts (4.5).
CREATE TABLE runs (
  id TEXT PRIMARY KEY CHECK (length(id) = 36),
  scope TEXT NOT NULL CHECK (length(scope) BETWEEN 3 AND 128),
  playbook TEXT NOT NULL CHECK (length(playbook) BETWEEN 1 AND 1024),
  mode TEXT NOT NULL CHECK (mode IN ('check', 'apply')),
  status TEXT NOT NULL CHECK (status IN ('starting', 'running', 'passed', 'failed', 'canceled', 'lost')),
  holds INTEGER NOT NULL CHECK (holds IN (0, 1)),
  record BLOB NOT NULL
) STRICT;
CREATE INDEX runs_pair ON runs (scope, playbook, id);
CREATE INDEX runs_status ON runs (status, id);

-- The hosts of a run, for the History filter and the lock keys (4.5).
-- slot 0 holds the key 'name:<host name>' of an SSH host, and NULL for a local host.
-- slot 1 holds the key 'addr:<address>:<port>' of an SSH host.
CREATE TABLE run_hosts (
  run_id TEXT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  host_name TEXT NOT NULL CHECK (length(host_name) BETWEEN 1 AND 100),
  slot INTEGER NOT NULL CHECK (slot IN (0, 1)),
  lock_key TEXT CHECK (lock_key IS NULL OR length(lock_key) BETWEEN 6 AND 300),
  PRIMARY KEY (run_id, host_name, slot),
  CHECK ((slot = 0 AND (lock_key IS NULL OR lock_key LIKE 'name:%'))
      OR (slot = 1 AND lock_key IS NOT NULL AND lock_key LIKE 'addr:%'))
) STRICT, WITHOUT ROWID;
CREATE INDEX run_hosts_lock ON run_hosts (lock_key, run_id) WHERE lock_key IS NOT NULL;
CREATE INDEX run_hosts_name ON run_hosts (host_name, run_id);

CREATE TABLE run_manifests (
  run_id TEXT PRIMARY KEY REFERENCES runs (id) ON DELETE CASCADE,
  manifest BLOB NOT NULL
) STRICT;

CREATE TABLE run_output (
  run_id TEXT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  seq INTEGER NOT NULL CHECK (seq > 0),
  byte_offset INTEGER NOT NULL CHECK (byte_offset >= 0),
  bytes BLOB NOT NULL,
  PRIMARY KEY (run_id, seq)
) STRICT, WITHOUT ROWID;

CREATE TABLE run_events (
  run_id TEXT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  seq INTEGER NOT NULL CHECK (seq > 0),
  line BLOB NOT NULL,
  PRIMARY KEY (run_id, seq)
) STRICT, WITHOUT ROWID;

-- The cache of the outlines, by the SHA-256 of the input of the helper (2.26).
CREATE TABLE outlines (
  hash BLOB PRIMARY KEY CHECK (length(hash) = 32),
  bytes BLOB NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX outlines_age ON outlines (created_at);

-- The plan of each run (2.26).
CREATE TABLE run_plans (
  run_id TEXT PRIMARY KEY REFERENCES runs (id) ON DELETE CASCADE,
  plan BLOB NOT NULL
) STRICT;

-- A key that the page encrypted (11.5). The server never decrypts `blob`.
CREATE TABLE stored_keys (
  name TEXT PRIMARY KEY
    CHECK (length(name) BETWEEN 1 AND 64 AND name GLOB '[A-Za-z0-9]*' AND name NOT GLOB '*[^A-Za-z0-9._-]*'),
  type TEXT NOT NULL CHECK (type IN ('ed25519', 'ecdsa-p256', 'ecdsa-p384', 'rsa')),
  fingerprint TEXT NOT NULL CHECK (length(fingerprint) BETWEEN 1 AND 128),
  public_key TEXT NOT NULL CHECK (length(public_key) BETWEEN 1 AND 2048),
  blob BLOB NOT NULL CHECK (length(blob) BETWEEN 1 AND 8192),
  created_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- The guard of the column `status` (4.36). A run that ended keeps its status.
CREATE TRIGGER runs_status_guard BEFORE UPDATE OF status ON runs
WHEN NEW.status <> OLD.status AND NOT (
     (OLD.status = 'starting' AND NEW.status IN ('running', 'failed', 'canceled', 'lost'))
  OR (OLD.status = 'running' AND NEW.status IN ('passed', 'failed', 'canceled', 'lost')))
BEGIN
  SELECT RAISE(ABORT, 'runs.status: this change is not a change of 4.36');
END;
```

The SQLite file holds no table for a lock, for a sealed input or for a sign request, and no column for a Stop request. The profile `volume` keeps the sealed inputs and the relay in memory (2.25). A lock is the result of a query on `runs` and `run_hosts` (4.5).

### 2.19 Profile `postgres`: the files

In the profile `postgres`, the files of the volume are rows of PostgreSQL. The tree is a set of paths, as in Git: a folder has no row. One database holds one volume. The table `volumes` has one row, with the volume id of `storage.volume` (6.10). At start, a row with another id stops Pupitre, and the message names the id.

The tables, the sequence, the function and the trigger of the store are in the schema `pupitre`. Each connection sets `search_path` to `pg_catalog, pupitre`, and the function of 2.20 sets the same path. So an object of another schema never replaces an object of the store or of PostgreSQL.

```sql
CREATE TABLE pupitre_meta (
  singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
  store_schema integer NOT NULL CHECK (store_schema > 0),
  key_check text NOT NULL CHECK (key_check ~ '^[0-9a-f]{64}$')
);

-- One value for each write of a file. A writer takes the lock of the change barrier in shared mode
-- before it takes a value (below).
CREATE SEQUENCE pupitre_change_seq AS bigint;

CREATE TABLE volumes (
  id text PRIMARY KEY CHECK (id ~ '^[a-z0-9][a-z0-9-]{0,62}$'),
  created_at timestamptz NOT NULL
);

-- The current files. A delete sets bytes and etag to NULL and keeps the row.
CREATE TABLE files (
  volume text NOT NULL REFERENCES volumes (id),
  path text NOT NULL CHECK (octet_length(path) BETWEEN 1 AND 1024),
  bytes bytea,
  etag bytea CHECK (octet_length(etag) = 32),
  version bigint NOT NULL CHECK (version > 0),
  change_seq bigint NOT NULL,
  updated_at timestamptz NOT NULL,
  PRIMARY KEY (volume, path),
  CHECK ((bytes IS NULL) = (etag IS NULL))
);
CREATE INDEX files_change_seq ON files (change_seq);

-- The versions of each path (2.15). A version `delete` has no bytes and no etag.
CREATE TABLE file_versions (
  volume text NOT NULL,
  path text NOT NULL,
  version bigint NOT NULL CHECK (version > 0),
  kind text NOT NULL CHECK (kind IN ('create', 'save', 'edit', 'delete', 'external', 'import')),
  bytes bytea,
  etag bytea CHECK (octet_length(etag) = 32),
  saved_at timestamptz NOT NULL,
  PRIMARY KEY (volume, path, version),
  CHECK ((kind = 'delete') = (bytes IS NULL)),
  CHECK ((bytes IS NULL) = (etag IS NULL))
);
```

These rules apply to the writes:

- A write is one transaction. It locks the row of its volume in `volumes` with `SELECT ... FOR UPDATE`, so two writes of one volume cannot together go above a limit of 2.30. Then it takes the barrier of the poll in shared mode, so a poll waits for one write at most. It locks the row of the path in the same way and checks the precondition. Then it inserts the version and writes the row of `files` with a new value of `pupitre_change_seq`.
- The etag of a row is the SHA-256 of its column `bytes` (2.8). The precondition compares with the hash of the bytes of the locked row. An outside `UPDATE` can write other bytes. The next write then stores a version of kind `external`.
- A delete writes `bytes` and `etag` as `NULL` and keeps the row, so that a poll sees the delete.
- A statement has the timeout `storage.postgres.statement_timeout`. A pool of `storage.postgres.max_connections` connections serves all calls. A call that waits longer than `storage.postgres.connect_timeout` for a connection fails with `store_unavailable`.
- Each connection sets the isolation level `read committed`, whatever the default of the database or of the account. The locks of 2.20 and of this section need it.
- The profile does not model symbolic links, file modes or empty folders. Pupitre writes files with the mode 0644 and folders with the mode 0755 only when it exports (2.29).
- The seed of 2.29 writes one file in one transaction, as a version of kind `create`. The transaction uses the same locks as each other write. Its precondition is that the path has no version of any kind.
- With `storage.read_only = true`, no transaction writes `files` or `file_versions` (2.32).

The poll reads the files that have a `change_seq` above its marks. A transaction takes a value of the sequence before its commit. A slow transaction can thus commit a lower value after a faster one. A poll that ran between the two commits would skip the slow row for good. The barrier prevents this. It is one advisory lock of the database with the key `0x5075706974726332`.

- Each writer takes the lock in shared mode before it takes a value of the sequence. This includes `import-volume`. The lock ends with the transaction of the writer.
- The load and the poll take the lock in exclusive mode, read the rows with one statement, and end their transaction.
- The exclusive lock waits for each writer that began before it. When the poll reads, no writer holds a value that is not committed.
- A writer waits only for the writers of its volume (above). A poll that waits longer than `storage.postgres.statement_timeout` fails with `store_unavailable`. The model keeps its state and the poll tries again at the period `storage.postgres.poll_interval`.

The volume `revision` of the profile `postgres` is the highest `change_seq` that the poll saw.

### 2.20 Profile `postgres`: the run state

In the profile `postgres`, PostgreSQL also holds the run state. The tables are the tables of 2.18 with PostgreSQL types, and three tables for the lease, the sealed inputs and the relay.

```sql
-- One row for each run. `record` holds the canonical bytes of the run record (2.22).
-- `relay_polled_at` is the time of the last poll of the signer route (2.25).
-- `stop_requested_at` is the time of a Stop request (2.22, 4.29).
CREATE TABLE runs (
  id text PRIMARY KEY CHECK (char_length(id) = 36),
  scope text NOT NULL CHECK (char_length(scope) BETWEEN 3 AND 128),
  playbook text NOT NULL CHECK (octet_length(playbook) BETWEEN 1 AND 1024),
  mode text NOT NULL CHECK (mode IN ('check', 'apply')),
  status text NOT NULL CHECK (status IN ('starting', 'running', 'passed', 'failed', 'canceled', 'lost')),
  holds boolean NOT NULL,
  relay_polled_at timestamptz,
  stop_requested_at timestamptz,
  record bytea NOT NULL
);
CREATE INDEX runs_pair ON runs (scope, playbook, id);
CREATE INDEX runs_status ON runs (status, id);

CREATE TABLE run_hosts (
  run_id text NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  host_name text NOT NULL CHECK (char_length(host_name) BETWEEN 1 AND 100),
  slot smallint NOT NULL CHECK (slot IN (0, 1)),
  lock_key text CHECK (lock_key IS NULL OR char_length(lock_key) BETWEEN 6 AND 300),
  PRIMARY KEY (run_id, host_name, slot),
  CHECK ((slot = 0 AND (lock_key IS NULL OR lock_key LIKE 'name:%'))
      OR (slot = 1 AND lock_key IS NOT NULL AND lock_key LIKE 'addr:%'))
);
CREATE INDEX run_hosts_lock ON run_hosts (lock_key, run_id) WHERE lock_key IS NOT NULL;
CREATE INDEX run_hosts_name ON run_hosts (host_name, run_id);

CREATE TABLE run_manifests (
  run_id text PRIMARY KEY REFERENCES runs (id) ON DELETE CASCADE,
  manifest bytea NOT NULL
);

CREATE TABLE run_output (
  run_id text NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  seq bigint NOT NULL CHECK (seq > 0),
  byte_offset bigint NOT NULL CHECK (byte_offset >= 0),
  bytes bytea NOT NULL,
  PRIMARY KEY (run_id, seq)
);

CREATE TABLE run_events (
  run_id text NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  seq bigint NOT NULL CHECK (seq > 0),
  line bytea NOT NULL,
  PRIMARY KEY (run_id, seq)
);

CREATE TABLE outlines (
  hash bytea PRIMARY KEY CHECK (octet_length(hash) = 32),
  bytes bytea NOT NULL,
  created_at timestamptz NOT NULL
);
CREATE INDEX outlines_age ON outlines (created_at);

CREATE TABLE run_plans (
  run_id text PRIMARY KEY REFERENCES runs (id) ON DELETE CASCADE,
  plan bytea NOT NULL
);

CREATE TABLE stored_keys (
  name text PRIMARY KEY CHECK (name ~ '^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$'),
  type text NOT NULL CHECK (type IN ('ed25519', 'ecdsa-p256', 'ecdsa-p384', 'rsa')),
  fingerprint text NOT NULL CHECK (char_length(fingerprint) BETWEEN 1 AND 128),
  public_key text NOT NULL CHECK (char_length(public_key) BETWEEN 1 AND 2048),
  blob bytea NOT NULL CHECK (octet_length(blob) BETWEEN 1 AND 8192),
  created_at timestamptz NOT NULL
);

-- The runner lease (2.21). The clock of the database decides.
-- `generation` grows at each acquire. The seal key fields hold the public part of the key
-- that the holder made at the start of its term (4.7). `seal_key_mac` protects them (2.21).
CREATE TABLE leases (
  name text PRIMARY KEY CHECK (name = 'runner'),
  holder text NOT NULL CHECK (octet_length(holder) BETWEEN 1 AND 256),
  expires_at timestamptz NOT NULL,
  generation bigint NOT NULL CHECK (generation > 0),
  seal_key_id text NOT NULL CHECK (octet_length(seal_key_id) BETWEEN 1 AND 64),
  seal_public_key bytea NOT NULL CHECK (octet_length(seal_public_key) = 32),
  seal_key_mac bytea NOT NULL CHECK (octet_length(seal_key_mac) = 32)
);

-- The vault password of a run, sealed in the page to the seal key (2.25, 11.11).
CREATE TABLE run_inputs (
  run_id text PRIMARY KEY REFERENCES runs (id) ON DELETE CASCADE,
  sealed bytea NOT NULL CHECK (octet_length(sealed) BETWEEN 1 AND 8192),
  key_id text NOT NULL CHECK (octet_length(key_id) BETWEEN 1 AND 64),
  expires_at timestamptz NOT NULL
);
CREATE INDEX run_inputs_expiry ON run_inputs (expires_at);

-- The relay between the signer and the page (2.25, 4.24). `mac` protects each row (2.25).
CREATE TABLE sign_requests (
  run_id text NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  n bigint NOT NULL CHECK (n > 0),
  host_index integer NOT NULL CHECK (host_index >= 0),
  data bytea NOT NULL CHECK (octet_length(data) BETWEEN 1 AND 8192),
  reply bytea CHECK (octet_length(reply) BETWEEN 1 AND 4096),
  refused text CHECK (refused IN ('not_userauth', 'wrong_user', 'wrong_key', 'unknown_run',
                                  'host_not_approved', 'replay', 'cap_reached')),
  expires_at timestamptz NOT NULL,
  mac bytea NOT NULL CHECK (octet_length(mac) = 32),
  PRIMARY KEY (run_id, n),
  CHECK (reply IS NULL OR refused IS NULL)
);
CREATE INDEX sign_requests_expiry ON sign_requests (expires_at);

-- The guard of the column `status` (4.36). A run that ended keeps its status.
CREATE FUNCTION pupitre_runs_status_guard() RETURNS trigger LANGUAGE plpgsql SET search_path = pg_catalog, pupitre AS $$
BEGIN
    IF NEW.status IS DISTINCT FROM OLD.status AND NOT (
        (OLD.status = 'starting' AND NEW.status IN ('running', 'failed', 'canceled', 'lost'))
        OR (OLD.status = 'running' AND NEW.status IN ('passed', 'failed', 'canceled', 'lost'))
    ) THEN
        RAISE EXCEPTION 'runs.status: the change from % to % is not a change of 4.36', OLD.status, NEW.status
            USING ERRCODE = 'check_violation';
    END IF;
    RETURN NEW;
END
$$;
CREATE TRIGGER runs_status_guard BEFORE UPDATE OF status ON runs
    FOR EACH ROW EXECUTE FUNCTION pupitre_runs_status_guard();
```

These rules apply to the profile:

- The tables of the profile are the tables of 2.19 and of this section. The account that makes the store owns the tables, the function and the trigger.
- The check of the host holds (4.5), the check of the cap (4.6) and the insert of the run are one transaction. The transaction takes `pg_advisory_xact_lock` with the fixed key `0x5075706974726333` first. So two instances never accept two runs that hold one host. Part 4 owns the hold rule.
- The profile `volume` does the same in one transaction of its one writer.
- Each write of run state by the runner carries the `generation` of its lease (2.21).
- The profile has no lock table. A lock is the result of a query on `runs` and `run_hosts`.

### 2.21 The runner lease

A lease is a name, a holder, an end time and a `generation`. The profile `postgres` has one lease, with the name `runner` (4.7). The profile `volume` has no lease: the one process is the runner node.

- `acquire_lease(holder, ttl, seal key)`: the store gives the lease when it has no row, when its end time is past, or when the holder is the same. Else the store gives the holder and the end time.
- Each acquire makes `generation` grow by 1. It also writes the seal key id, the seal public key and `seal_key_mac` of the caller. A renew changes none of them.
- The holder writes `seal_key_mac`. It is the HMAC-SHA256 with the relay key (2.27). `read_seal_key` checks it. A row with a wrong MAC gives no key, and the route of 5.24 gives `runner_unavailable`.
- The input of `seal_key_mac` is these items in order. An SSH string is a 4-byte big-endian length and the bytes.
  - The bytes `pupitre seal key v1` and U+000A.
  - The generation, as an 8-byte big-endian integer.
  - The seal key id, as an SSH string.
  - The 32 bytes of the seal public key.
- `renew_lease(holder, generation, ttl)`: the store moves the end time when the holder and the generation are the same and the end time is in the future. Else it gives `Lost`.
- `release_lease(holder, generation)`: when the holder and the generation are the same, the store sets the end time to the time of the database. It keeps the row. So `generation` never goes back, and the next acquire gives a larger one.
- `read_seal_key`: any instance reads the seal key id and the seal public key from the row. A lease that has ended gives no key. Then the route of 5.24 gives `runner_unavailable`.

The store uses the clock of the database for the end time. The fence is the `generation`. These calls of the runner are the fenced writes: `update_run`, `append_output`, `append_events`, `put_manifest`, `put_plan`, `take_inputs`, `delete_inputs` and `put_sign_request`. Each one names the holder and the generation.

The statement of each write checks the holder and the generation against the lease row. A runner that stopped for a time cannot write after another holder takes the lease. It gets `Lost` and stops its children (4.7).

### 2.22 Runs in the store

The store keeps each run record (4.35) as canonical bytes (2.9) in the column `record`. The columns `id`, `scope`, `playbook`, `mode`, `status` and `holds` repeat facts of the record, for the filters and the locks. A row whose columns are not the members of its record gives `Corrupt` for `get_run` and `update_run`. `list_runs` leaves such a row out, with a log event (6.30). The column `relay_polled_at` of the profile `postgres` is not a fact of the record. It holds the time of the last poll of the signer route (2.25).

These are the rules of the methods:

- `create_run(record, holds, inputs)`: the record has the status `starting`. `inputs` is the sealed blob and its key id, or none. The store checks the host holds and the cap in one transaction, and inserts the run, its hosts and its inputs (2.20, 2.25). A conflict gives `host_busy` or `runner_busy`.
- `get_run(id)` and `list_runs(scope, playbook, host, status, before, limit)`: the list is in the order of the id, newest first.
- `update_run(expected, record)`: the store replaces the record when its stored status is `expected`. The new status is `expected` or a status that 4.36 permits after it. Another stored status gives `Conflict`, and another new status gives `BadTransition`.
- `prune_runs(keep)`: remove the oldest final runs above `keep`, with their hosts, output, events, manifest and plan. A run with the status `starting` or `running` is never removed. `keep` is `runner.runs_keep` (6.12).
- `request_stop(id)`: the store marks a Stop request on a run with the status `starting` or `running` (4.29). The answer is `true` for a new mark, and `false` when the run has a mark already. A final run gives `Conflict`. Each instance can call it, with no fence (2.21).
- `read_stop_requests()`: the ids of the runs with the status `starting` or `running` and a mark, in the order of the ids. The runner node reads them at step 1 of 4.7.
- In the profile `postgres`, the mark is the column `stop_requested_at` of `runs`, by the clock of the database (2.20). In the profile `volume`, the mark is in the memory of the process, as the relay (2.25). A restart loses it. The mark has no MAC: a person who can write the database can only stop a run with it.

The store gives each run record a MAC. So the runner can refuse a record that a person wrote outside Pupitre (4.28). The member `mac` of the record holds 128 lower-case hexadecimal characters: the MAC of the immutable part, then the MAC of the state part. Each one is an HMAC-SHA256 with the run key of 2.27.

- The input of the immutable MAC is the bytes `pupitre run mac v1`, U+000A, and the canonical bytes of an object. The object holds the immutable members of 4.35.
- The input of the state MAC is the bytes `pupitre run state mac v1`, U+000A, the immutable MAC as text, U+000A, and the canonical bytes of an object. The object holds the state members of 4.35.
- The member `mac` is in neither input. The immutable MAC holds the run id, so the state of one record never fits another record.
- `create_run` writes `mac` and replaces a `mac` that the caller gives.
- `update_run` computes the state MAC again only when the stored record has a valid MAC. The immutable MAC never changes. So a write of Pupitre never signs a state that a person wrote outside the store.
- `update_run` gives `Conflict` when the stored record has a `node` and the new state has another `node` or none. So a Stop of a run with no node fails after the claim, and the route reads the run again (4.29).
- A record with no `mac`, a `mac` of another length, or a `mac` that does not match is not authentic. The runner refuses it with the reason `record_not_authentic`.

### 2.23 Output and events in the store

- `append_output(id, offset, bytes)`: the store adds the bytes at `offset`. `offset` MUST be the current length of the output. Another value gives `Conflict` with no current value. The caller then reads the length with `read_output`. So a second call after a crash adds nothing two times.
- `read_output(id, offset, max)`: the bytes from `offset`, at most `max` bytes, and the current length.
- `append_events(id, first_seq, lines)`: the store adds the event lines with the numbers from `first_seq`. `first_seq` MUST be the next number. Another value gives `Conflict` with no current value.
- `read_events(id, after, limit)`: the lines with a number above `after`, at most `limit` lines.

The four methods give `NotFound` for a run that does not exist. The runner scrubs the output and the events before it calls these methods (4.26). The store never holds a secret value of a run. Part 4 gives the caps of the output and the events (4.27).

### 2.24 Stored keys in the store

The table `stored_keys` holds the blob that the page made (11.5). It also holds these clear fields: the name, the type, the public key, the fingerprint and the creation time. The server never decrypts the blob and never reads the passphrase.

- The table is in use only with `runner.server_key_store = true` (6.12). With `false`, Pupitre keeps the rows that exist, never reads them for a route and never writes a row. It writes the log event `key.store_ignored` at start (6.30).
- A blob has 8 KiB at most. A name matches the rule of 2.1.
- The count of rows has the cap `limits.max_stored_keys` (6.14). At the cap, `put_key` gives `limit_exceeded`.
- `put_key` creates a row. It never replaces one. A name that exists gives `already_exists`. To replace a key, the user deletes it and stores it again.
- With `runner.server_key_store = true`, a key whose creation time is older than `runner.stored_key_max_age` (6.12) is deleted at the next list, at the next read and at start.
- The server checks the type and the size of the public key against the rules of `runner.key_types` and `runner.key_rsa_min_bits` before it stores the key (6.12).
- The place `this browser` is not in the store (11.6).

### 2.25 Relay rows and sealed inputs in the store

The sealed inputs of a run and the relay of the signer cross two instances: the instance that serves the page and the runner node. Part 4 gives the behaviour (4.9, 4.24). This section gives the storage, the deletion and the caps.

In the profile `postgres`, two tables hold them:

- `run_inputs` holds one row for each run. `create_run` writes it in the transaction of the run (2.22). The runner node reads it and deletes it at the start of the run, before the child starts.
- Pupitre also deletes the row when the run stops, when the run ends, and when `expires_at` passes. `expires_at` is the creation time plus `runner.input_ttl` (6.12). The runner node deletes the rows that are past `expires_at` with `purge_inputs`, at each poll period of its loop (4.7). A run whose inputs are past `expires_at` before the start ends with the reason `inputs_expired`.
- The row holds the blob that the page sealed to the seal key (11.11), and its key id. The column `sealed` holds the bytes of `epk` (32 bytes), then of `nonce` (12 bytes), then of `ciphertext` (11.11). The column `key_id` holds `key_id`. The profile `volume` keeps the same bytes in memory. The server never holds the plain vault password in a table.
- `sign_requests` holds one row for each sign request. The runner node inserts the row. The instance that serves the poll of the page shows it to the page and writes the reply or the refusal. The runner node reads the reply.
- A run has at most 2 x `runner.forks` open sign requests. The runner node keeps this bound (4.24). The store also refuses more than 200 open requests for one run, the bound for the largest `runner.forks` (6.12). The row has `expires_at` equal to its creation time plus `runner.ssh_sign_timeout` (6.12). Pupitre deletes the rows of a run when the run ends.
- The runner node writes each sign request with `mac`. It is the HMAC-SHA256 with the relay key (2.27). The input is these items in order:
  - The bytes `pupitre sign request v1` and U+000A.
  - The run id, as an SSH string (2.21).
  - `n` and the host index, each as an 8-byte big-endian integer.
  - The data, as an SSH string.

  The instance that serves the poll checks the MAC. It never gives the page a row with a wrong MAC. It deletes the row and writes a log event (6.30). A reply to such a row gives `NotFound`, and the runner node reads no reply for it.
- The instance that serves a poll of the signer route writes the time of the poll in `relay_polled_at` of the run, with `mark_relay_poll`. It uses the clock of the database. The runner node reads this time with `read_relay_poll` to find the state of the relay (4.24). The runner node compares this time with the clock of the database, never with its own clock.
- The instance of the page and the runner node read these tables every 200 ms while a run is live. Pupitre uses no `LISTEN` or `NOTIFY`.

In the profile `volume`, the same data lives in the memory of the one process. Pupitre never writes it to SQLite. A restart loses it. `create_run` keeps the sealed input in memory.

The memory holds each sealed input until the run starts or ends. In the profile `volume`, the memory holds at most 128 sets of sealed inputs and 128 rows of the relay. Each sign request in memory has the deadline `runner.ssh_sign_timeout`. In the profile `volume`, the memory has the caps of the columns of 2.20: 8192 bytes for the data of a sign request and 64 bytes for a key id.

A sign request in memory has no `mac`, because no other writer can reach the memory.

### 2.26 Outlines and run plans in the store

The helper makes the outline of a playbook (10.3). Two tables keep results:

- `outlines` is a cache. Its key is the SHA-256 of one text. The text holds the SHA-256 of the canonical input of the helper (10.4) and the SHA-256 of the helper. It also holds the path and the SHA-256 of each file of the volume. The same key gives the same outline, so no rule removes an entry for a change of a file.
- An outline whose member `ansible` is not the version that the start check of 7.8 found on this instance is not used. The server then runs the helper again and replaces the entry. The cache holds at most 1024 outlines. A new outline over this count removes the oldest outlines.
- `run_plans` keeps the plan of each run (10.21). A run has one plan. A second `put_plan` for a run gives `Conflict`, and a run that the store does not hold gives `NotFound`. The Details overlay of a past run reads it.

`prune_runs` removes the plan of each run that it removes (2.22). A plan is stored as canonical bytes (2.9). The store never parses a plan.

### 2.27 The secret key of the store

The key `storage.secret_key` gives 32 bytes as 64 lower-case hexadecimal characters (6.10). It is a secret: the file accepts it only with `_env` or `_file`. All instances of one store MUST have the same key.

Pupitre derives three keys from it with HKDF-SHA256 (RFC 5869), with the salt `pupitre` and an output of 32 bytes:

| Derived key | `info` | Use |
|---|---|---|
| Run key | `pupitre run mac v1` | The MAC of the run records (2.22) and the key check |
| Cursor key | `pupitre cursor v1` | The tag of the cursors of the lists (5.6) and of the options route (3.16) |
| Relay key | `pupitre relay mac v1` | The MAC of the seal key in the lease row (2.21) and of each sign request row (2.25) |

The key check is the 64 lower-case hexadecimal characters of the HMAC-SHA256 with the run key over the bytes `pupitre key check v1`. Pupitre writes it in `pupitre_meta` when it makes the store. At each start, the store compares it with the key of the configuration. A different value stops the start with the message `storage.secret_key does not match the key of the store`.

### 2.28 The schema version of the store

Each store has a store schema version. This version of Pupitre uses one base schema for each profile, with the number 3. It is the content of 2.18 for the profile `volume`, and of 2.19 and 2.20 for the profile `postgres`.

- At start, Pupitre reads the version. A database with no schema `pupitre` and no object of its own is an empty store. Such an object is a relation, a function or a type in a schema other than `pg_catalog`, `information_schema` and `pg_toast`. Pupitre makes the schema and the base schema in one transaction, and it writes the key check of 2.27. A database with such an object and no schema `pupitre` stops the start, and the message names the object. A schema `pupitre` with no table `pupitre_meta` stops the start.
- At start, Pupitre stops when an account other than the owner of the schema `pupitre` has the right `CREATE` on it. It also stops when such an account is a member of the owner, or when an object in the schema has another owner. It also stops when such an account has a right on a table of the schema. A trigger, a policy or a rule that the base schema does not make stops it too. A superuser of PostgreSQL and an account with `CREATEROLE` are not such accounts, because each one can become the owner (7.13). The message names the account or the object.
- A store of an earlier schema stops the start. The message names the store and says to make a new store. Pupitre never changes the tables of a store, and it has no import tool for an earlier store.
- A store of a later schema stops the start with the message `the store is newer than this binary`.
- A SQLite file whose `application_id` is not `PUPI` stops the start.

### 2.29 Import, export and seed of a volume

The commands of this section work on the profile `postgres` only. They move a folder in and out of the store. They are the only path between the two profiles. 6.27 owns the command lines. Pupitre has no Git sync.

This section also gives the seed. The seed is not a command: `serve` runs it at start (below).

`import-volume` reads a folder with the rules of 2.2 to 2.7 and the layout keys of the block `storage.volume` (6.10). Then it does these steps in one transaction:

1. Write each file of the folder as a version of kind `import` (2.15).
2. Write each file of the store that the folder does not hold as a version of kind `delete`.

The command stops before it writes anything, with a message that names the path, if the folder holds one of these:

- a file that is not a regular file, or a regular file with a link count above 1;
- a file above `limits.max_file_bytes`;
- a path of more than 1024 bytes;
- a file or a folder of an account other than the user of the command or root;
- a file or a folder that the group or the other users can write;
- more files or more bytes than `limits.max_volume_files` or `limits.max_volume_bytes`;
- more entries than `limits.max_volume_files` times `limits.max_file_depth`. The walk counts each regular file, each folder and each refused entry.

The command opens each folder and each file from the descriptor of its parent folder, and it never follows a link. A regular file that breaks another rule of 2.7 is imported. It is refused in the store too, and the command prints a warning with its path.

`export-volume` writes the current files to an empty folder. It reads them in one transaction, so that the folder is one consistent state. It writes files with the mode 0644 and folders with the mode 0755. It stops if the folder is not empty. The target folder follows the rule of the import for a folder.

Neither command moves runs or stored keys. Each command checks the etag of each file at the end. A difference stops the command with exit code 1.

**Which one to use.** The seed creates the files that the store never held. `import-volume` makes the store equal to a folder: it replaces the files that differ, and it deletes the files that the folder lacks. Use the seed to fill a new store from a folder of an image. Use `import-volume` to apply a changed folder to a store that holds files.

**The read-only store.** `import-volume` writes to the store, so it needs `storage.read_only = false`. With `true`, it stops with exit code 1 before it reads the folder (6.27). `export-volume` only reads, so it accepts `true`. The seed cannot run with `true` (2.32).

**The seed.** The key `storage.postgres.seed_path` names a folder (6.10). When the key is present, `serve` runs the seed at each start, and no other command runs it. The key is forbidden with `storage.read_only = true` (C17). The seed has these steps, in this order:

1. `serve` reads and checks the folder. It opens no store and no connection yet.
2. The stores open, and the schema checks and the start checks of the store run (6.15).
3. The seed writes the files that the store never held.
4. The runner loop starts. The first load of the model follows. Then the ports open.

A bad folder thus stops the start before any connection to the database. The folder is the input of the operator. It normally comes from the container image, and it can be read-only. Pupitre never changes it and never synchronises it with Git. Use `pupitre check-files` to check the folder before a deploy (6.33).

**The reader.** The seed reads the folder with the reader of `import-volume`. It uses the rules of 2.2 to 2.7 and the layout keys of the block `storage.volume`. It also makes the checks of owner, mode, links, link count and limits above. The user of `serve` takes the place of the user of the command.

The seed writes the bytes that step 1 read and checked. It never reads a file of the folder a second time. The bytes stay in memory until the end of the seed, within `limits.max_volume_bytes`.

The seed ignores each name that starts with `.` and each path of `storage.volume.excluded_dirs` (2.2). It never reads, checks or counts them. So an image build can copy `.git` into the folder. A folder with `.history/` is valid too, for example the folder of a writable volume of the profile `volume`. The seed reads no version file as a file.

**The stops.** The seed stops the start with a message that names the key `storage.postgres.seed_path`, the cause and the path, when one of these is true. It makes each check before it writes a file. Step 3 below checks the limits a second time.

- The folder is absent, or it is not a folder (a link is not a folder).
- The folder holds no regular file.
- A file or a folder fails a check of the list above.
- A regular file breaks a rule of 2.7, for example a rule of part 9 (9.3). The message names the rule.
- The folder holds more files than `limits.max_volume_files`, or more bytes than `limits.max_volume_bytes`.
- The walk meets more entries than `limits.max_volume_files` times `limits.max_file_depth`. Each regular file, each folder and each refused entry is one entry. A name that starts with `.` and an excluded folder never count. This bound stops a folder with many empty folders.
- The folder holds more inventories than `limits.max_inventories`, more playbooks than `limits.max_playbooks`, or an inventory with more hosts than `limits.max_hosts_per_inventory`. The reader builds the model of the folder to check the refused files, so this check costs little.
- The files to create would take the store above one of these two limits (below).

This is one difference from `import-volume`. The import accepts a regular file that breaks another rule of 2.7 and prints a warning. The seed stops. A file that the store never held MUST be a file that Pupitre accepts.

**The write.** Before it writes, the seed makes one read transaction. It reads the held paths and the kind of their head version. A path is held when the store has a version of it of any kind, with `delete` included. A path that this read finds held is counted from the read (step 5), with no transaction. For each other path, in the byte order of the paths, one transaction does steps 1 to 5:

1. Lock the row of the volume and take the barrier of the poll in shared mode (2.19).
2. Look for a version of the path. If there is one, go to step 5.
3. Check the limits of 2.30 with the files and the bytes that the store holds at this moment. The new file must fit. If it does not, the seed stops the start with the message of the stops above, and it names the limit key.
4. Insert the version 1 with the kind `create`, and write the row of `files` with a new value of the change sequence (2.19). Commit. The file counts as `created`.
5. The path is held. If the head version of the path has the kind `delete`, the path counts as `deleted`. Else compare the SHA-256 of the file of the folder with the etag of the stored file. Equal bytes count as `unchanged`, and other bytes count as `kept`. Write nothing. Step 2 also covers a path that another instance created after the read.

The read hashes the stored bytes of a held path only when their length is the length of the file of the folder. A stored row of another length is not hashed, and it counts as `kept`. A start with a folder that did not change hashes each held row one time.

The seed never changes, moves or deletes a file that the store holds. A path with a version of kind `delete` is not created again. The page cannot delete a file, because no route deletes a file (5.7). So only `import-volume` makes this version, and the seed needs no other rule for it. The seed makes no version of kind `external`. A version that the seed makes has no mark of its own: the kind is `create`, and the event of the seed gives the provenance.

Before it writes the first file, the seed reads the held paths. Let `m` and `t` be the count and the bytes of the files to create. Let `E` and `B` be the count and the bytes of the files that the store holds. When `m` is 0, the seed makes no limit check. When `m` is above 0, the seed stops if `E + m` is above `limits.max_volume_files`, or if `B + t` is above `limits.max_volume_bytes`.

Step 3 checks the limits again in each transaction. So a write of another instance at the same time cannot take the store above a limit. A stop at step 3 leaves the files that the seed wrote before.

The seed keeps the counts of its own writes in memory, with the highest change number of the table at its last write. In each transaction, the seed compares this number with the highest change number of the table. The lock of the row of the volume keeps other writers out of the comparison. When the two numbers differ, another writer wrote. Then the seed reads the counts of the store again in this transaction. So the time of one file does not grow with the count of files that the store holds.

**Several instances and a crash.** The lock of the row of the volume (step 1) orders the writers of one volume. So two instances that seed together never write one path two times. For each path, the first instance creates it. The second finds it held, and it counts `unchanged` when the bytes are equal and `kept` when they differ. This is never an error. The seed needs no lock other than the locks of 2.19.

Each file is complete after its transaction. A crash leaves the files that were written. The next start counts them `unchanged` and creates the others.

**Writer and counters.** The seed is a writer. Each file that it creates takes a value of the change sequence, and it counts for the limits of 2.30. The revision of the volume counts these writes (2.19). Another instance sees the new files at its next poll.

**The result.** At the end, the seed writes the log event `store.seed.done` (6.30). It holds the path of the folder and the time of the seed. It holds the counts `files`, `created`, `unchanged`, `kept` and `deleted`, and the paths of the `kept` files. The counts are the counts of this instance. `files` is the count of files that the seed read. It is the sum of the four other counts.

**A database fault.** A fault of the database during the seed is a fault of a start check (6.15). The start stops with a message that names the key `storage.postgres` and the cause. Pupitre does not try again. The files that the seed wrote stay, and the next start completes the seed.

**Known limits.** The bound of `kept_paths` is 50, because a path is short and a log line stays small. `check-files` writes `ok: N files` on the standard output, so a CI job can read the count. A fault of the database during the seed stops the start. An instance that has `seed_path` needs `runner.enabled = true` when a playbook holds a task. Without the runner, the rule A1 refuses the module and the start stops. A supervisor restarts the process, and the next start completes the seed.

The seed reads each file of the folder, also a file that the store holds already. So after an upgrade, a seed folder with a file that a new rule refuses stops the start. Fix the image, or remove `seed_path`.

**The drift.** The folder of the seed and the store are two copies. The seed makes no change after the first start of a path. A file of the folder that changes after this start does not change the store. An edit in the page stays, and the seed never writes the folder back. To apply a changed file, run `import-volume` or edit the file in the page.

### 2.30 The limits of the folder and the store

These keys bound the folder and the store. 6.14 and 7.10 own the values.

| Key | What it bounds | At the limit |
|---|---|---|
| `limits.max_volume_files` | The files of the volume. In the profile `volume`, the walk also counts the folders and the refused entries. Each walk of a folder also stops above this limit times `limits.max_file_depth` entries (2.29) | The folder is above the limit (below). A write that goes above gives `limit_exceeded` |
| `limits.max_volume_bytes` | The bytes of all current files | A write that goes above gives `limit_exceeded` |
| `limits.max_file_bytes` | The bytes of one file | A larger file is refused (2.7). A write gives `limit_exceeded`. |
| `limits.max_file_depth` | The segments of a path | A deeper file is refused (2.7). A write gives `limit_exceeded`. |
| `limits.max_yaml_depth` | The depth of a YAML file | The reader refuses the file (2.5) |
| `limits.max_inventories` | The inventories of the volume | A create that goes above gives `limit_exceeded` |
| `limits.max_hosts_per_inventory` | The hosts of one hosts file | A write that goes above gives `limit_exceeded` |
| `limits.max_playbooks` | The playbooks of the volume | A create that goes above gives `limit_exceeded` |
| `limits.max_stored_keys` | The stored keys, with `runner.server_key_store = true` | `put_key` gives `limit_exceeded` (2.24) |
| `storage.sqlite.max_bytes` | The SQLite file | `create_run` gives `store_over_limit` (2.18) |
| `runner.runs_keep` | The final runs | `prune_runs` removes the oldest (2.22) |
| `storage.volume.history_keep` | The versions of a path | Pupitre removes the oldest (2.15) |

The seed of 2.29 is a writer. Each file that it creates counts against `limits.max_volume_files` and `limits.max_volume_bytes`. A limit that the seed meets stops the start, and it gives no answer `limit_exceeded`. The seed also compares the folder of the seed with these two limits and with the limits of the model, as 2.29 says.

A folder that is above a limit at start has this effect. In the profile `volume`, the start stops with a message that names the key and the limit. In the profile `postgres`, the start goes on. The model keeps no file, a write gives `store_over_limit`, and the readiness probe of the ops listener fails (5.27). The model loads again at each poll.

After the start, a rescan or a poll that finds a folder above a limit keeps the last good model. It writes a log event (6.30), and a write gives `store_over_limit`. When an operator removes the extra files, the next rescan or poll recovers the model. A person who has no access to the store cannot remove them. So the operator removes them in the folder or in the rows, outside the API.

### 2.31 Contract suites

The crate `pupitre-store` holds two suites, one for `FileStore` and one for `RunStore`. Each suite runs on both profiles. A property is a case of the suite.

The suite `FileStore` proves these properties:

- A create and a read give the same bytes and etag, and version 1.
- A write with the current etag makes the next version. A write with an etag that is not current gives `conflict` with the current etag and changes nothing.
- Two writes with one etag at the same time: exactly one succeeds.
- A create on a path that exists gives `already_exists`.
- A value edit of 2.13 gives `unchanged` for a retry, `conflict` for a value that another writer changed, and no change outside the span.
- The verification of 2.13 refuses a splice that changes another node or other bytes.
- An outside change gives a version of kind `external` at the next write (2.15).
- A rescan or a poll reports a changed, a new and a removed file (2.17).
- Each rule of 2.7 refuses a file. A refused file blocks only the pairs that use it.
- `history_keep` removes the oldest versions and keeps the numbers.
- A crash between the version and the file leaves a head version that the next write handles as `external`.
- `import-volume` and `export-volume` give the same etags (2.29).
- `seed_file` on the profile `postgres` creates a path that has no version, with the version 1, the kind `create` and the etag of the bytes. A second call with the same bytes gives `unchanged` and writes nothing. A call with other bytes gives `kept` and writes nothing.
- `seed_file` gives `deleted` for a path whose head version has the kind `delete`, and it writes no version.
- Two `seed_file` calls for one path at the same time give exactly one `created`, one version and no error.
- `seed_file` on the profile `volume` gives `Unsupported`.
- With `storage.read_only = true`, each method that writes gives `ReadOnly`, writes nothing and takes no lock. This holds for `put`, `edit`, `create_files`, `import_volume` and `seed_file`, on both profiles. The methods that read give the same answers as with `false`. The check of `ReadOnly` comes first. On the profile `volume`, `import_volume` and `seed_file` give `ReadOnly` with `true` and `Unsupported` with `false`.

The suite `RunStore` proves these properties:

- `update_run` with a stored status that is not the expected one gives `Conflict`. A transition that 4.36 forbids is refused, also by an outside `UPDATE`.
- The check of the host holds and the insert of the run are one step. Two Applies on one host at the same time: exactly one succeeds. Two Applies with the same host under two names or two inventories conflict.
- A plain Check holds nothing and is never refused for a host.
- The cap `runner.max_parallel` refuses a run over the cap with `runner_busy`.
- `append_output` and `append_events` with a wrong offset or number give `Conflict` and add nothing.
- `prune_runs` removes the oldest final runs with their rows, and never a live run.
- `request_stop` marks a live run one time and gives `Conflict` for a final run. `read_stop_requests` gives only live runs with a mark.
- A lease: acquire, a second acquire gives the holder, renew, the end time passes, a second holder acquires, the first renew gives `Lost`. `generation` grows at each acquire. A release, then an acquire by another holder, gives a larger `generation`.
- A fenced write (2.21) with an old `generation` gives `Lost` and changes nothing.
- `create_run` writes the run and its inputs in one step. No reader sees the run with no inputs.
- A row of `run_inputs` is read and deleted by the runner node. A row past `expires_at` is never read.
- A row of `sign_requests` past `expires_at` is never read. The reply of a request goes to the runner node once.
- A sign request row or a lease row with a wrong MAC is never given to a caller (2.21, 2.25).
- A stored key is created and never replaced. A name that exists gives `already_exists`. A key over the cap gives `limit_exceeded`. A key older than the maximum age is deleted.
- A wrong `storage.secret_key` stops the open. A store of an earlier schema stops the open.
- The MAC of a record that a person changed outside the store is not authentic.
- With `storage.read_only = true`, each method of `RunStore` works as with `false` (2.32).

The seed of 2.29 has the cases of this table. Each case is a test. The cases about the store run in the crate `pupitre-store`. The cases about the folder and the start run in the crate `pupitre` and in the acceptance tests (8.12).

| Case | Expected result |
|---|---|
| First start, empty store, a folder of N files | `store.seed.done` has `files = N`, `created = N`, `unchanged = 0`, `kept = 0`, `deleted = 0`. It has `path` and `duration_ms`. Each path has one version: the version 1, the kind `create`, the etag of the bytes. |
| Second start, same folder | `created = 0`, `unchanged = N`, `kept = 0`. No version and no change number is new. The revision of the volume does not change. |
| A file edited in the page, then a start | `kept = 1`, and `kept_paths` names the path. The bytes and the head version of the path do not change. |
| A path that `import-volume` deleted, then a start | The path is not created again. `deleted` counts it, `kept` does not, and its head version stays `delete`. |
| A file of the store changed in the store with other bytes, then a start | `kept` counts it. The seed writes nothing for it. |
| Two instances start at the same time on an empty store | Both start. Each path has exactly one version. The sum of `created` of the two events is N. |
| A fault that stops the seed after K files, then a start | The second start gives `created = N - K` and `unchanged = K`. Each path has exactly one version. |
| A folder with an entry `.history/` and an entry `.git/` | The seed ignores both. It does not count their files. The start goes on. |
| A path of `storage.volume.excluded_dirs` in the folder | The seed ignores the path. It does not count it. |
| The folder is absent | The start stops. The message names `storage.postgres.seed_path` and the path of the folder. The store has no new version. |
| The folder is bad and the database is stopped | The start stops with the message of the folder, not with a message of the database. The server opens no connection. |
| The path of the key is a file, or a link to a folder | The start stops with the same message. |
| The folder holds no regular file | The start stops with the message of the key and the path. |
| A regular file that breaks a rule of 2.7 | The start stops. The message names the key, the path of the file and the rule. `import-volume` of the same folder imports the file with a warning. |
| A symbolic link in the folder | The start stops. The message names the key and the path of the link. |
| A file with a link count above 1 | The start stops. The message names the key and the path. |
| A file or a folder that the group can write | The start stops. The message names the key and the path. |
| A file or a folder of an account other than the user of `serve` or root | The start stops. The message names the key and the path. |
| A folder with more files than `limits.max_volume_files`, and a folder with more bytes than `limits.max_volume_bytes` | The start stops. The message names the key, the limit key and the folder. The store has no new version. |
| A store that holds E files, a folder with M new files, and E + M above `limits.max_volume_files` | The start stops before the seed writes a file. The message names the key and the limit key. |
| The same with the bytes and `limits.max_volume_bytes` | The start stops before the seed writes a file. |
| A store above a limit and a folder with no new file | The seed does not stop for the limit of the store. It counts `unchanged` and `kept`. |
| After a seed, a write of the page that goes above a limit | The write gives `422 limit_exceeded`. The seeded files count for the limit. |
| More `kept` files than the bound of `kept_paths` (6.30) | `kept` holds the full count. `kept_paths` holds the paths of the bound. |
| The database stops during the seed | The start stops. The message names the key `storage.postgres`. The next start completes the seed. |
| `storage.read_only = true` with `storage.postgres.seed_path` | `check-config` stops. The message names both keys (6.16). |
| `storage.postgres.seed_path` that is not absolute or not canonical | `check-config` stops. The message names the key, the rule and the value (6.6). |
| `check-config`, `print-config`, `import-volume` and `export-volume` with an absent folder | None of them reads the folder. None of them stops for it. |
| `check-files` on a good seed folder | It prints `ok: N files` and exits with 0. It opens no connection. |
| `check-files` on a folder with three faults | It prints three lines in the byte order of the paths and exits with 1. |
| `check-files` with the profile `postgres` and no `seed_path` | It exits with 1 and the message of 6.33. |
| `check-files` with the profile `volume` on a good folder | It reads the folder of `storage.volume.path`. It takes no lock, makes no file and prints `ok: N files`. |
| `print-config` with and without the key | With the key, it prints the line of the key and the source. Without the key, it prints no line for it (6.22). |

The read-only store of 2.32, the key renames of 6.10 and the command `check-files` (6.33) have the cases of this table. Each case is a test.

| Case | Expected result |
|---|---|
| `PUT`, `PATCH` and `POST` of `/api/files` with `read_only = true`, mode `open` | Each gives `403 read_only_store`, `retryable` false, the message `The store is read-only.` The store and the revision do not change. |
| The same three routes, mode `authzen`, the PDP says `true` to `file.read` | Each gives `403 read_only_store`. The PDP receives no question `file.write`. |
| The same three routes, mode `authzen`, the PDP says `false` to `file.read` | Each gives the `403 forbidden` of a person who has no right, as with `false`: `action` is `file.write`. The body has no word `read_only_store`. |
| The same three routes, mode `authzen`, the PDP fails | Each gives `503 pdp_unavailable`. |
| A `PUT` with a body that is not valid JSON and `read_only = true` | The answer is `400 bad_request` (3.13, steps 5 and 6). |
| A read route with `read_only = true` | The answer is the same as with `false`. |
| `PUT /api/keys`, `DELETE /api/keys` and a Check with `read_only = true` | They work as with `false`. |
| An Apply with `read_only = true` in each profile | It runs. The run copy holds the files of the volume (4.10). The volume has no new file and no `.history/`. |
| `GET /.well-known/procurauth/actions` with `read_only = true` | The document has no `file.write`. The counts of 3.12 and the check C9 follow. |
| `GET /api/session` | The member `read_only` is `true` or `false` as the key says. |
| Profile `volume`, `read_only = true`, a read-only mount with a leftover `.<16 hex>.tmp` | The start works. The file stays. No probe file appears. The folder `.history/` is not made. |
| Profile `volume`, `read_only = true`, an external change (a file written outside) | The next rescan shows the new file in the tree. No version is written. |
| Profile `volume`, `read_only = false`, a read-only mount | The start stops. The message names `storage.volume.path` and the cause. |
| Profile `volume`, `read_only = false`, a leftover `.<16 hex>.tmp` | The start removes the file. |
| After a start with `read_only = false` | The root holds no `.<16 hex>.tmp` file. |
| Profile `volume`, `read_only = false`, a read-only mount and a leftover `.<16 hex>.tmp` | The start stops on the probe. The message names `storage.volume.path`. |
| `read_only = true` and a second instance on the same volume | The second start stops on the `flock` of the root, as with `false`. |
| `read_only = true`, an empty volume folder | The start stops with `storage.volume "<id>" is a read-only store and holds no file`. |
| `read_only = true`, the profile `postgres`, no file in the store | The start stops with `storage.postgres is a read-only store and holds no file`. |
| `read_only = true`, the profile `postgres` | The account writes the run tables. The table `files` and the table `file_versions` do not change. |
| `import-volume` with `read_only = true` | Exit 1 and the message `storage.read_only: expected false for a command that writes to the store, found true`. The store does not change. |
| `export-volume` with `read_only = true` | It works. |
| `read_only = true` with `storage.postgres.seed_path` | `check-config` stops. The message names both keys. |
| `read_only = true` with `storage.volume.history_keep`, and `read_only = false` without it | `check-config` stops. The message names both keys. |
| A 0.1.1 file with no `storage.read_only` | `check-config` stops. The message names the key, the type `boolean` and says that the attribute is missing. |
| A 0.1.1 file with `read_only = false`, the renames of 6.34 and no `rescan_interval`, `max_bytes`, `max_connections`, `connect_timeout`, `statement_timeout` or `poll_interval` | Each gives its own error that names the key and its type or range. |
| A 0.1.1 file as it is | `check-config` stops at stage 1 with the missing `storage.read_only` and the unknown `sslmode` and `tls`. The errors of stage 3 appear after the fix (6.21). |
| A 0.1.1 file with `sslmode`, or with the block `tls` | `check-config` stops: `storage.postgres.sslmode: unknown attribute` and `storage.postgres.tls: unknown block`. |
| `tls_mode = "verify-full"` with no `ca_file` | `check-config` stops (C19). |
| `tls_mode = "verify-full"`, an IP address as `host`, no `server_name` | `check-config` stops (C20). The message says that the host is an IP address. |
| `tls_mode = "verify-full"`, a DNS name as `host`, no `server_name` | The name that the certificate holds is the host. |
| `tls_mode = "disable"` with `ca_file` or with `server_name` | `check-config` stops (C19). |
| `check-files`, profile `volume`, a good folder | `ok: N files`, exit 0. No lock, no file written, no connection. |
| `check-files`, a configuration with `password_file` that does not exist | The command does not read it. It does not stop for it. |
| `print-config` with `verify-full`, a DNS host and no `server_name` | The line `storage.postgres.server_name = "<host>" (derived)`. |
| `GET /api/tree` with `read_only = true` | `volume.history_keep` is absent. |
| A seed folder with more inventories, playbooks or hosts than `limits.max_inventories`, `limits.max_playbooks` or `limits.max_hosts_per_inventory` | The start stops. The message names the key, the limit key and the folder. |
| A seed folder with a file name that holds a line end or ESC | The start stops. The message holds the path as a JSON string (6.33). |
| `check-files`, profile `volume`, `read_only = true`, an empty folder | One fault, exit 1. |
| `check-files` in the profile `postgres`, run by a user that does not own the folder | One fault for each file, exit 1. |
| `check-files`, profile `volume`, files that another account owns | No owner fault. The command reports only the refused files. |
| `print-config` with `read_only = true` | The line `storage.read_only = true` shows with the source `file`. |

### 2.32 The read-only store

The key `storage.read_only` is necessary in both profiles (6.10). With `true`, the instance never writes a file of the volume. Use it when the files come from another source, for example a mount that Git keeps current or an image that holds the files. With `false`, the page and the API write files as 2.12 to 2.19 tell.

**What stays writable.** The key limits the files. It does not limit the run state. These items stay writable with `true`, in both profiles:

| Item | Where it lives |
|---|---|
| The runs, their output and their events | `runs`, `run_output` and `run_events` (2.18, 2.20) |
| The plans and the outlines | `run_plans` and `outlines` (2.26) |
| The lease of the runner node, and the relay of the requests | `leases` and `sign_requests` (2.20, 2.21) |
| The sealed inputs of a run | `run_inputs` (2.20, 2.25) |
| The host locks and the manifests | `run_hosts`, `run_manifests` (2.18, 2.20) |
| The stored keys | `stored_keys` (2.24) |
| The file of SQLite, the PostgreSQL run tables and their locks | The store of the run state (2.18, 2.20) |
| The counter of the revision of the volume in memory | The process (2.17) |

A Check and an Apply work with `true`. A run reads a copy of the files that the runner node makes at the start of the run (4.10). The run never reads the live volume, and it never writes into it. The copy goes in `runner.work_dir`, so the volume can be a read-only mount.

**The files.** With `true`, the routes that write a file give `403 read_only_store`. These are `PUT /api/files`, `PATCH /api/files` and `POST /api/files` (5.7). No route deletes a file, so none needs a rule. The refusal is not retryable, and its message is `The store is read-only.` The refusal makes no write, no lock and no version. It comes at step 8 of 3.13, so a body that is not valid gets its own error first.

The routes of the stored keys (`PUT /api/keys` and `DELETE /api/keys`) and the routes of the runs are not routes of files. They work as with `false`.

**The volume.** In the profile `volume`, with `true`, Pupitre at the open:

- removes no leftover temporary file, and makes no write probe (2.16);
- takes the exclusive `flock` of the root, because a `flock` needs no write right;
- never makes the folder `.history/` and never writes in it.

The rescan still reads the files (2.17). A change that comes from outside gives a new etag, for example a `git pull` or a sidecar that syncs the folder. The model, the tree and the page then show the new files. A version of kind `external` is not written, because no write happens.

**The profile `postgres`.** With `true`, the files in the store do not change. The account of `serve` still writes the run tables. So the account of `serve` needs no change of its rights. A change of a file comes only from `import-volume` or from an earlier seed (2.29). The configuration file of `import-volume` has `false`.

**The empty store.** A read-only store that holds no file stops the start. The message is `storage.volume "<id>" is a read-only store and holds no file` for the profile `volume`, and `storage.postgres is a read-only store and holds no file` for the profile `postgres`. In the profile `volume`, the store holds no file when the folder has no regular file of the model. A refused file counts as a file. In the profile `postgres`, it holds no file when the table `files` has no live file.

A row of a deleted file is no live file. A store above a limit of 2.30 is not empty.

A store that holds no file could never get one, so the instance would serve an empty page.

**The commands.** `import-volume` refuses `true` (6.27). `export-volume` accepts it. `check-files` accepts both values (6.33). In the profile `postgres` with `true`, it has no folder to check (6.33 item 2).

**The access model.** With `true`, the instance does not publish the action `file.write` (3.3). The session answer has the member `read_only` (5.8). The page shows no control that writes a file (12.3).
