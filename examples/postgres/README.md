# Example: the profile `postgres`

This example is a complete configuration file for the profile `postgres` and the access mode `authzen`. It has no Ansible folder: the files are in PostgreSQL. All names are synthetic.

The page [Operations](../../docs/OPERATIONS.md) tells how to run this profile. The command `pupitre import-volume` loads an Ansible folder into the database.

## Rules of the example

- The file is the example of part 6.19 of the specification.
- Each secret is a file below `/run/secrets`. The files hold the key of the store, the PostgreSQL account and password, the public keys of the edge, and the PDP token. Change the paths to the paths of your deployment.
- The key `storage.postgres.tls_mode` is `verify-full`, so the key `ca_file` is necessary. The key `server_name` is optional here, because `host` is a DNS name.
- The key `storage.read_only` is `false`. No key of the block `storage` has a default, so the file sets each one.
- The instance has `runner.execute = true`. It can be the runner node. An instance that is not a candidate has `runner.execute = false` and none of the keys of the runner node.
- The key `runner.cgroup` is `delegated`. The service manager must give a cgroup subtree to Pupitre (see [Operations](../../docs/OPERATIONS.md)).
- The script `tools/check-examples.sh` runs `pupitre check-config` and `pupitre print-config` on `pupitre.hcl`. The check fails when the file is not valid.
