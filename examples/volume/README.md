# Example: the profile `volume`

This example runs Pupitre with the profile `volume`, the access mode `open` and one runner node. All data are synthetic.

The guide [docs/GETTING-STARTED.md](../../docs/GETTING-STARTED.md) tells each step. This file lists the content.

## Files

| Path | Content |
| --- | --- |
| `pupitre.hcl` | The configuration file. It is the example of part 6.18 of the specification. |
| `ansible/` | A small Ansible folder. The guide copies it to `/srv/ansible`. |
| `ansible/inventories/production/hosts.yml` | One inventory with the group `web` and two hosts. |
| `ansible/inventories/production/group_vars/web.yml` | The SSH user of the group `web`. |
| `ansible/playbooks/site.yml` | A playbook with two Run variables: `app_greeting` and `app_port`. |
| `ansible/roles/app/` | A role with one task. The task writes `/tmp/pupitre-example.conf` from a template. |
| `ansible/ansible.cfg` | One option: `forks = 3`. |

## Rules of the example

- The addresses of the hosts are in the range `192.0.2.0/24`, which is for documents. Change them to the addresses of your test hosts.
- The block `playbooks` lists two modules. The role uses `ansible.builtin.template` only.
- The key `runner.allow_apply_in_open_mode` is `false`. So the page starts a Check and refuses an Apply. The task of the role changes nothing in a Check.
- The key `runner.server_key_store` is `false`. The page can keep a key in the browser only.
- The file `/etc/pupitre/known_hosts` is not in the example. The guide makes it. Each line names a host by its inventory host name: `web-01` or `web-02`.
- The script `tools/check-examples.sh` runs `pupitre check-config` and `pupitre print-config` on `pupitre.hcl`. The check fails when the file is not valid.
