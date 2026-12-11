# Configuration

Pupitre reads one HCL file. This page tells the rules of the file, the two profiles and the commands that check it. The page does not list each key. The [configuration reference](configuration-reference.md) lists each block and each key. It comes from the table of keys in the code, so it always agrees with the program.

Part 6 of the [specification](SPECIFICATION.md) gives the full rules.

## One file, one source

Each command that needs a configuration takes `--config <path>`. The short form is `-c`. The path is absolute. There is no default path. The commands `version`, `help` and `print-reference` read no configuration.

The file is the only source of the configuration. Pupitre reads an environment variable only when the file names it with `_env`. It reads a file other than the configuration file only when a key names it with `_file`. Pupitre reads the file one time, at start. A change of the file has an effect after a restart.

## The nine rules

| Rule | What Pupitre does |
| --- | --- |
| Closed schema | An unknown block, an unknown attribute, a duplicate attribute, a duplicate block and a duplicate label stop the start. |
| Fail-fast | A configuration error stops Pupitre before it opens a port. The message names the key, the expected type or range, and the value. |
| No coercion | Pupitre never changes a value. The text `"5"` is not the integer `5`. A value out of range stops the start. |
| Typed once | Pupitre parses the file one time into one typed structure. The rest of the code reads only this structure. |
| Single source | Pupitre clears its environment at start. No library reads `OTEL_*`, a proxy variable or a CA store variable. |
| `_env` and `_file` | An attribute takes its value from one place that the file names. A secret accepts only `_env` and `_file`. |
| Documented defaults | A key with a default can be absent. A key that the table marks optional can be absent too. Each other key that applies is necessary. |
| Effective configuration | `print-config` shows the value and the source of each key. `serve` writes the same values in its start log. |
| Contradictions | Two keys that contradict each other stop the start. |

A key that sets exposure, identity, storage, access or the power of the runner has no default. Examples are `server.listen`, `access.mode` and `runner.max_hosts`. You must set these keys on purpose. No key of the block `storage` has a default. A key outside this block that only bounds a resource can have a default.

## Syntax

The file is a subset of HCL. It has blocks, one labelled block and attributes (`name = value`). The labelled block is `volume "web" { }` in the block `storage`. It holds attributes only.

A value is a literal. It is a text in double quotes, a whole number, `true`, `false`, or a list in brackets. A text ends on its line. A comment starts with `#` or `//`, or sits between `/*` and `*/`. The reader refuses expressions, operators, functions, variables, templates, heredocs, objects and `null`.

A syntax error and a duplicate attribute stop the check at once. Each other error shows in a list, in the order of the file.

## Values

| Kind | Syntax | Examples | Refused |
| --- | --- | --- | --- |
| Duration | A text with one whole number and one suffix: `ms`, `s`, `m` or `h` | `"500ms"`, `"2h"` | `"1m30s"`, `"1.5s"`, `"30"`, `"1d"` |
| Size | A whole number of bytes | `1048576` | `"1MiB"`, `"1048576"` |
| Integer | A whole number with no sign and no zero at the start | `16`, `0` | `16.0`, `"16"`, `+16`, `016` |
| Boolean | `true` or `false` | `true` | `"true"`, `1`, `yes` |
| Text | A text in double quotes | `"deploy"` | `deploy` |
| List | Texts or whole numbers in brackets | `["a", "b"]`, `[22, 2222]` | |

The keys `access.identity.max_age` and `access.identity.clock_skew` are whole numbers of seconds. The text `"1500ms"` stops the start for these two keys.

## `_env` and `_file`

A key that accepts the indirection has three forms. Give exactly one.

- `<name> = "..."`: the value is in the file.
- `<name>_env = "VAR"`: the value is in the environment variable `VAR`.
- `<name>_file = "/path"`: the value is the content of the file, without the last line end.

```hcl
storage {
  secret_key_file = "/etc/pupitre/store-key"
}
```

These rules apply:

- Two forms for one key stop the start. No form for a necessary key also stops the start.
- A secret accepts only `_env` and `_file`. A secret in clear text in the file stops the start. The error never shows the value.
- A variable that is not set, or that is empty, stops the start. A file that Pupitre cannot read stops the start. An empty file also stops the start.
- A value that starts or ends with a space or a line end stops the start. A value that is not UTF-8 stops the start.
- A `_file` value has 65,536 bytes at most. The error names the key and the variable or the path.
- The names `SSL_CERT_FILE` and `SSL_CERT_DIR` stop the start when a `_env` attribute names them.

The [reference](configuration-reference.md) shows in the column Forms which keys accept V, E and F. A key with only V accepts no `_env` and no `_file`.

## No path prefix

The block `server` has no key for a path prefix. Pupitre serves each route from the root `/`. A proxy can publish Pupitre under a prefix, for example `/pupitre/`. The proxy removes the prefix before it calls Pupitre. [Operations](OPERATIONS.md#path-prefixes) has an example for nginx and one for Traefik. A file that has the key `server.base_path` stops the start with the error `server.base_path: unknown attribute`.

## Paths

A path of a key is absolute and canonical. It has no `.` or `..` segment, no repeated `/` and no `/` at the end. It has 1 to 4,096 bytes.

A relative path names a place below the root of the volume. The keys `inventories_dir`, `playbooks_dir` and each item of `excluded_dirs` are relative paths. They have no `/` at the start and no `/` at the end.

A CA file and a `_file` value are regular files. Pupitre opens them without a symbolic link at the last part of the path.

## The three stages

The commands `check-config`, `print-config` and `serve` run three stages. A stage runs only when the stage before it has no error.

1. Stage 1 checks the keys, the forms and the reads of `_env` and `_file`.
2. Stage 2 checks the values: the paths, the lists, the URLs, the keys and the certificates.
3. Stage 3 checks the contradictions between keys.

The command `serve` also runs the start checks of its profile before it opens a port. For example, the volume must exist and must be a folder mount. The runner node checks the kernel, the sandbox, the folder `runner.secrets_dir`, `ansible-playbook` and the cgroup.

An error has the form `<key>: <message> (line <n>)`. The key is in the form that `print-config` uses, for example `storage.volume "web".path`. Pupitre stops after 10 errors for one key, and after 100 errors in one list.

## The profile `volume`

The profile `volume` serves one Ansible folder on disk. One instance runs. The configuration has the block `storage.volume` and the block `storage.sqlite`. It has no block `storage.postgres`. It also has none of the keys `runner.lease_ttl` and `runner.input_ttl`.

The command `pupitre print-reference --format hcl --profile volume` prints a complete file. The file `examples/volume/pupitre.hcl` is this file with a store key in a persistent path. It has no telemetry, the mode `open` and the runner node with the sandbox `landlock`. [The guide](GETTING-STARTED.md) uses it.

```hcl
storage {
  secret_key_file = "/etc/pupitre/store-key"
  read_only       = false

  volume "web" {
    path            = "/srv/ansible"
    rescan_interval = "5s"
    inventories_dir = "inventories"
    playbooks_dir   = "playbooks"
    excluded_dirs   = ["secrets"]
    history_keep    = 100
  }

  sqlite {
    path      = "/var/lib/pupitre/state.db"
    max_bytes = 4294967296
  }
}

access {
  mode = "open"
}
```

The label of the volume, here `web`, is the volume id. It is part of the tree of the access model. The key `excluded_dirs` names folders that Pupitre does not read, for example a folder of secrets. A folder of the list must not hold the folder of the inventories or the folder of the playbooks.

## The profile `postgres`

The profile `postgres` keeps the files and the run state in PostgreSQL. Several instances can serve at one time. The configuration has the block `storage.volume` and the block `storage.postgres`. It has no block `storage.sqlite`. It has none of the keys `storage.volume.path` and `storage.volume.rescan_interval`.

The command `pupitre print-reference --format hcl --profile postgres` prints a complete file. The file `examples/postgres/pupitre.hcl` is this file. It has TLS to PostgreSQL, the mode `authzen` and the runner node with the sandbox `landlock`. Each secret is a file below `/run/secrets`.

The block `storage.postgres` can hold the optional key `seed_path`. It names a folder that fills a new store at start. It needs `storage.read_only = false`.

The key `tls_mode` is `verify-full` or `disable`. With `verify-full`, the key `ca_file` is necessary. The key `server_name` is optional for a host name, and necessary for an IP address. [Operations](OPERATIONS.md) tells how to use them.

The key `storage.read_only` is necessary in both profiles. With `true`, Pupitre writes no file of the volume, and the keys `history_keep` and `seed_path` are forbidden. [Operations](OPERATIONS.md) has a section for it. The part 6.34 of the specification tells how to rewrite a file of 0.1.1.

An instance that is not a candidate for the runner node has `runner.execute = false` and none of the keys of the runner node. It keeps `runner.enabled` and the keys that the reference marks for each instance.

[Operations](OPERATIONS.md) tells how to run this profile.

## Contradictions

Stage 3 gives an error for each rule below. A rule that names a key with a default applies to the default when the key is absent.

| Id | Keys | Rule |
| --- | --- | --- |
| C1 | `server.listen`, `server.ops_listen` | The two keys have the same port. |
| C2 | `storage.sqlite`, `runner.enabled`, `runner.execute` | The profile `volume` has `runner.enabled = true` and `runner.execute = false`. The one instance is the runner node. |
| C3 | `storage.sqlite`, `storage.postgres` | Both blocks are present, or none is present. |
| C4 | `storage.volume` | The block is absent, or more than one block is present. |
| C5 | `storage.volume.path`, `storage.volume.rescan_interval`, `storage.postgres` | One of the two keys is present with `storage.postgres`. The key `storage.volume.path` is absent with `storage.sqlite`. |
| C6 | The paths of the volume or of the seed folder, of SQLite, of the runner and of the lists | Two paths overlap, or one is inside the other. The configuration file or the path of a `_file` value is inside the data folder. A path of `runner.sandbox_read_paths` is `/`, `/home`, `/etc`, `/run`, `/dev`, `/tmp` or `/var`. |
| C7 | `access.pdp.plain_http`, `access.pdp.url` | The value of `plain_http` does not agree with the scheme of the URL. |
| C8 | `telemetry.ca_file`, `telemetry.otlp_endpoint` | The CA file is absent with an `https` endpoint, or present with an `http` endpoint. |
| C9 | `access.mode`, `access.options_max_questions`, `limits.max_inventories`, `storage.read_only` | The mode is `authzen`, and `options_max_questions` is below the larger of the two numbers of the access part. |
| C10 | `runner.lease_ttl`, `runner.input_ttl`, `storage.sqlite` | One of the two keys is present with `storage.sqlite`. |
| C11 | `runner.run_timeout` and four other timeouts | A timeout is equal to, or above, `runner.run_timeout`. |
| C12 | `runner.key_types`, `runner.key_rsa_min_bits` | The key `key_rsa_min_bits` is present and the list has no `rsa`, or it is absent and the list has `rsa`. |
| C13 | `access.mode`, `runner.allow_apply_in_open_mode` | The mode is `authzen` and the key is present. |
| C14 | `storage.volume.excluded_dirs` and the two folders | An excluded folder is equal to, or holds, the folder of the inventories or of the playbooks. |
| C15 | `limits.max_stored_keys`, `runner.server_key_store` | `limits.max_stored_keys` is in the file, and `runner.server_key_store` is not `true`. |
| C16 | `runner.stored_key_max_age` and the two key stores | The key is present and both stores are `false`, or it is absent and one store is `true`. |
| C17 | `storage.read_only`, `storage.postgres.seed_path` | The key `read_only` is `true` and `seed_path` is present. |
| C18 | `storage.read_only`, `storage.volume.history_keep` | `read_only` is `false` and `history_keep` is absent, or `read_only` is `true` and `history_keep` is present. |
| C19 | `storage.postgres.tls_mode`, `ca_file`, `server_name` | `tls_mode` is `verify-full` and `ca_file` is absent, or `tls_mode` is `disable` and `ca_file` or `server_name` is present. |
| C20 | `storage.postgres.tls_mode`, `host`, `server_name` | `tls_mode` is `verify-full`, `host` is an IP address and `server_name` is absent. |

## Warnings

A warning never stops the start. `serve` writes it in the log at the level `warn`, at each start. `check-config` writes it on the standard error.

| Event | Cause |
| --- | --- |
| `access.mode_open` | `access.mode = "open"` |
| `access.pdp_plain_http` | `access.pdp.plain_http = true` |
| `runner.apply_in_open_mode` | `runner.allow_apply_in_open_mode = true` |
| `telemetry.plain_http` | An `http` endpoint for OTLP |
| `runner.sandbox_none` | `runner.sandbox = "none"` with `runner.enabled = true` |

## The commands

| Command | What it does |
| --- | --- |
| `pupitre serve --config <path>` | Start the server. |
| `pupitre check-config --config <path>` | Run the three stages. Print `the configuration is valid`. It sends nothing on the network and reads no file of the volume. Use `check-files` to check the files. |
| `pupitre check-files --config <path>` | Check the files of the volume, or of the seed folder, before a deploy. It reads no secret and opens no connection. It prints each fault and exits with 1 on a fault. |
| `pupitre print-config --config <path>` | Print the effective configuration. |
| `pupitre print-reference --format hcl --profile volume` | Print a complete file for the profile `volume`. Use `postgres` for the other profile. |
| `pupitre print-reference --format markdown` | Print the configuration reference. |
| `pupitre import-volume --config <path> --from <folder>` | Load a folder into the volume of the profile `postgres`. |
| `pupitre export-volume --config <path> --to <folder>` | Write the volume of the profile `postgres` into an empty folder. |
| `pupitre version` | Print the version and the licence. `--version` and `-V` do the same. |
| `pupitre help` | Print the usage text. `--help` and `-h` do the same. |

Each path of an option is absolute. A relative path, a repeated option, an unknown option and an unknown command give the exit code 2. The exit code 1 is a configuration error or a failure. The exit code 0 is a success.

The commands `sandbox-exec`, `ssh-signer` and `ssh-broker` are for the runner. Pupitre starts them itself. Do not start them by hand.

## `print-config`

The command prints one line for each key that has a value, in the order of the table of keys. Each line has the value and the source.

```text
server.listen = "127.0.0.1:8080"  # file
server.max_connections = 1024  # default
storage.profile = volume (derived)
storage.secret_key = <hidden>  # file:/etc/pupitre/store-key
storage.volume "web".path = "/srv/ansible"  # file
```

- The source is `file`, `env:VAR`, `file:/path` or `default`.
- A secret shows as `<hidden>`.
- A key of the labelled block shows its label, as in `storage.volume "web".path`.
- The line `storage.profile` has no source. It shows `(derived)`: the profile follows from the block `storage.sqlite` or `storage.postgres`.

The commands `import-volume` and `export-volume` read the `_env` and `_file` values of the block `storage` only. A value that they do not read shows as `<not read>`.

At start, `serve` writes the line `server.config` at the level `info`. The field `config` holds the value of each key. The field `sources` holds the source of each key whose source is not `file`. A secret is `"<hidden>"`.

## Limits of the file

| Limit | Value |
| --- | --- |
| Size of the configuration file | 1 MiB |
| Size of the content of a `_file` value | 65,536 bytes |
| Errors for one key | 10, then one line `and <n> more errors` |
| Errors in one list | 100, then one line `and <n> more errors` |

## See also

- [Configuration reference](configuration-reference.md): each block, each key, each default and each form.
- [The guide](GETTING-STARTED.md): the profile `volume` from zero to the first Check.
- [Operations](OPERATIONS.md): the stores, the runner node and the probes.
- [Examples](../examples/volume/README.md): complete files for the two profiles.
