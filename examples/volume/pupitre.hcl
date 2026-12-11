# Profile "volume": one instance, one Ansible folder on disk, the access mode "open".
# This file is the example of the guide docs/GETTING-STARTED.md. All paths and names are examples.

server {
  listen     = "127.0.0.1:8080"
  ops_listen = "127.0.0.1:9090"
  base_path  = "/"
}

log {
  level = "info"
}

telemetry {
  enabled = false
}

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

runner {
  enabled                  = true
  execute                  = true
  allow_apply_in_open_mode = false
  max_hosts                = 100
  work_dir                 = "/var/lib/pupitre/runner"
  secrets_dir              = "/run/pupitre"
  ansible_playbook         = "/usr/bin/ansible-playbook"
  ansible_python           = "/usr/bin/python3"
  path                     = "/usr/local/bin:/usr/bin:/bin"
  known_hosts_file         = "/etc/pupitre/known_hosts"
  ssh_kex_policy           = "prefer"
  run_timeout              = "2h"
  sandbox                  = "landlock"
  cgroup                   = "none"
  collections_paths        = []
  key_types                = ["ed25519", "ecdsa-p256"]
  key_require_passphrase   = true
  key_min_kdf_rounds       = 100
  server_key_store         = false
  browser_key_store        = true
  stored_key_max_age       = "720h"
}

playbooks {
  modules = ["ansible.builtin.template", "ansible.builtin.systemd_service"]
  lookups = []
}
