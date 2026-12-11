# Profile "postgres": two instances or more, the files and the run state in PostgreSQL, the access mode "authzen".
# This file is the example of docs/OPERATIONS.md. All paths and names are examples.

server {
  listen        = "0.0.0.0:8080"
  ops_listen    = "0.0.0.0:9090"
  base_path     = "/"
  allowed_hosts = ["pupitre.example.test"]
}

log {
  level = "info"
}

telemetry {
  enabled = false
}

storage {
  secret_key_file = "/run/secrets/pupitre/store-key"
  read_only       = false

  volume "web" {
    inventories_dir = "inventories"
    playbooks_dir   = "playbooks"
    excluded_dirs   = ["secrets"]
    history_keep    = 100
  }

  postgres {
    host              = "db-01.example.test"
    port              = 5432
    database          = "pupitre"
    user_file         = "/run/secrets/pg/username"
    password_file     = "/run/secrets/pg/password"
    tls_mode          = "verify-full"
    ca_file           = "/run/secrets/pg-ca/ca.crt"
    server_name       = "db-01.example.test"
    max_connections   = 8
    connect_timeout   = "5s"
    statement_timeout = "10s"
    poll_interval     = "5s"
  }
}

access {
  mode = "authzen"

  identity {
    header           = "X-Identity-Token"
    issuer           = "https://example.org"
    audience         = "pupitre"
    public_keys_file = "/run/secrets/edge/jwks.json"
    max_age          = "5m"
    clock_skew       = "1m"
  }

  pdp {
    url             = "https://example.com:4182"
    token_file      = "/run/secrets/pdp/token"
    ca_file         = "/run/secrets/pdp/ca.pem"
    plain_http      = false
    timeout         = "500ms"
    cache_ttl       = "30s"
    max_connections = 4
  }
}

runner {
  enabled                = true
  execute                = true
  max_hosts              = 100
  work_dir               = "/var/lib/pupitre/runner"
  secrets_dir            = "/run/pupitre"
  ansible_playbook       = "/usr/bin/ansible-playbook"
  ansible_python         = "/usr/bin/python3"
  path                   = "/usr/local/bin:/usr/bin:/bin"
  known_hosts_file       = "/etc/pupitre/known_hosts"
  ssh_kex_policy         = "prefer"
  run_timeout            = "2h"
  sandbox                = "landlock"
  cgroup                 = "delegated"
  collections_paths      = []
  key_types              = ["ed25519", "ecdsa-p256", "rsa"]
  key_rsa_min_bits       = 3072
  key_require_passphrase = true
  key_min_kdf_rounds     = 100
  server_key_store       = true
  browser_key_store      = true
  stored_key_max_age     = "720h"
}

playbooks {
  modules = ["ansible.builtin.template", "ansible.builtin.systemd_service"]
  lookups = []
}
