# Getting started

This guide takes the profile `volume` from zero to the first Check. It uses the example in `examples/volume`. The example has one configuration file and a small Ansible folder. All data are synthetic.

Pupitre has two profiles. The profile `volume` serves one Ansible folder on disk, with one instance. This guide uses it. The profile `postgres` is for several instances. It can also fill a new store from the Ansible folder of a container image. [Operations](OPERATIONS.md) tells how to run it.

## What you need

- A Linux machine with the architecture amd64. It is the runner node. For arm64, build the binary from the source (see [Development](DEVELOPMENT.md)).
- Linux 6.12 or later with Landlock. A kernel that cannot enforce Landlock of ABI 6 stops the start (4.20 of the [specification](SPECIFICATION.md)).
- `ansible-playbook` of ansible-core 2.19 or 2.20 on this machine. Pupitre checks the version at start. With the sandbox `landlock`, ansible-core 2.21 stops the start.
- The `ssh` client of OpenSSH 8.9 or later on this machine, and `ssh-keygen` and `ssh-keyscan`.
- One test host with Python 3 and OpenSSH 9.6 or later. It accepts an SSH login of the account `deploy` with a key. The role of the example writes one file in `/tmp` on this host.
- A browser on the same machine. The page needs a secure context: `localhost` works, and plain HTTP to another name does not (11.14 of the specification).
- `curl`, `tar`, `sha256sum`, `openssl` and `sudo`.

The user of Pupitre has no login session and no user manager of systemd. The start stops when `/run/user/<uid>/bus` or `/run/user/<uid>/systemd/private` exists for this user (6.15). So this guide makes a system user.

## 1. Download Pupitre

Download the archive and the checksum file. Check the archive, then unpack it. Put the binary in a folder of your `PATH`.

```sh
VERSION=0.1.3
curl -fsSLO "https://github.com/ProcurAuth/pupitre/releases/download/v${VERSION}/pupitre_${VERSION}_linux_amd64.tar.gz"
curl -fsSLO "https://github.com/ProcurAuth/pupitre/releases/download/v${VERSION}/SHA256SUMS"
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf "pupitre_${VERSION}_linux_amd64.tar.gz"
sudo install -m 0755 "pupitre_${VERSION}_linux_amd64/pupitre" /usr/local/bin/pupitre
pupitre --version
```

The last command prints `pupitre 0.1.3` and the licence. The binary is static. It needs no library. To build it from the source, read [DEVELOPMENT.md](DEVELOPMENT.md).

## 2. Make the user and the folders

The example file names these paths. Make them, and give them to the user `pupitre`.

```sh
sudo useradd --system --home-dir /var/lib/pupitre --shell /usr/sbin/nologin pupitre
git clone --depth 1 https://github.com/ProcurAuth/pupitre.git
sudo install -d -o pupitre -m 0700 /etc/pupitre /var/lib/pupitre /var/lib/pupitre/runner /run/pupitre
sudo install -d -o pupitre -m 0755 /srv/ansible
sudo cp -R pupitre/examples/volume/ansible/. /srv/ansible/
sudo chown -R pupitre /srv/ansible
sudo install -o pupitre -m 0600 pupitre/examples/volume/pupitre.hcl /etc/pupitre/pupitre.hcl
```

The folder `/srv/ansible` is the Ansible folder. Pupitre edits its files, so the user `pupitre` owns it. It must be a folder mount. A single-file bind mount stops the start.

The folder `/run/pupitre` is `runner.secrets_dir`. It must be on `tmpfs`, outside `/dev/shm`, with the mode 0700. The folder `/run` is a `tmpfs` on most systems. This folder goes away at a reboot, so make it again after a reboot. [Operations](OPERATIONS.md) has a service unit that makes it.

The key `runner.ansible_python` of the example is `/usr/bin/python3`. It MUST be the interpreter that Ansible uses. Run `ansible-playbook --version` and read the path in the line `python version`. Change the key in `/etc/pupitre/pupitre.hcl` when the path is not the same.

## 3. Make the keys

**The key of the store.** The store needs a key of 32 random bytes, as 64 hexadecimal characters. The configuration names the file and never holds the value. Pupitre uses the key for the MAC of the run records.

```sh
openssl rand -hex 32 | sudo -u pupitre tee /etc/pupitre/store-key >/dev/null
sudo chmod 0600 /etc/pupitre/store-key
```

Keep a copy of this file. A store that a different key made stops the start with the message `storage.secret_key does not match the key of the store`.

**The SSH key.** The page signs each SSH login, so the server needs no SSH key. You make a key for the page. The page accepts only an OpenSSH key with a passphrase, with 100 `bcrypt` rounds or more. The example sets `runner.key_require_passphrase = true` and `runner.key_min_kdf_rounds = 100`.

```sh
ssh-keygen -t ed25519 -a 100 -f "$HOME/pupitre-example-key"
```

Type a passphrase when the command asks. Add the public key `pupitre-example-key.pub` to `~deploy/.ssh/authorized_keys` on each test host. The private key stays on this machine, and the page reads it from the file.

**The host keys.** The broker connects only to hosts with a pinned key. The file `runner.known_hosts_file` has one line for each host, with the inventory host name and not the address. Change the addresses in the commands to the addresses of your test hosts. Change the same addresses in `/srv/ansible/inventories/production/hosts.yml`.

```sh
{
  ssh-keyscan -t ed25519 192.0.2.10 | awk '{print "web-01", $2, $3}'
  ssh-keyscan -t ed25519 192.0.2.11 | awk '{print "web-02", $2, $3}'
} | sudo -u pupitre tee /etc/pupitre/known_hosts >/dev/null
```

If one machine is the two test hosts, scan its address two times. Each line gives the key of one machine only.

## 4. Check the configuration

The command `check-config` runs the three stages of the checks. It sends nothing on the network. It prints each error with the key, the expected type or range, and the value.

```sh
sudo -u pupitre pupitre check-config --config /etc/pupitre/pupitre.hcl
sudo -u pupitre pupitre print-config --config /etc/pupitre/pupitre.hcl
```

The first command prints `the configuration is valid`. The second command prints the value of each key and its source: `file`, `default`, `env:VAR` or `file:/path`. A secret shows as `<hidden>`.

```text
server.listen = "127.0.0.1:8080"  # file
server.max_connections = 1024  # default
storage.profile = volume (derived)
storage.secret_key = <hidden>  # file:/etc/pupitre/store-key
```

Try a mistake. Change `max_hosts = 100` to `max_hosts = "100"` and run the first command again. Pupitre stops, and the message names the key and the expected type. Remove the mistake.

The command `check-config` does not read the Ansible folder. It does not check the `tmpfs` folder, the known hosts file, the kernel or `ansible-playbook`. The command `serve` checks them at start.

## 5. Start the server

```sh
sudo -u pupitre pupitre serve --config /etc/pupitre/pupitre.hcl
```

The log goes to the standard error, one JSON object on each line. The line `server.config` holds the effective configuration. The configuration has the mode `open`, so the page asks for no login. A reverse proxy guards the page in a real deployment (see [ACCESS.md](ACCESS.md)). Pupitre writes the warning `access.mode_open` at each start.

The listeners are on `127.0.0.1`. The main listener serves the page at port 8080. The ops listener at port 9090 serves `/livez`, `/readyz` and `/metrics`.

```sh
curl -s http://127.0.0.1:9090/readyz
```

The probe prints `ok` when each check holds: the store, the model of the volume and the runner loop. Else it gives `503` with the name of the first check that fails. Open `http://localhost:8080/` in the browser.

## 6. Start the first Check

The page shows a header, four tabs and the Run tab. The selector at the left of the header shows the pair: `production / site.yml`. The inventory `production` has the hosts `web-01` and `web-02`. The playbook `site.yml` targets the group `web`.

1. Read the host chip at the right of the tab row. It shows `2 / 2 hosts`: both targeted hosts are selected. A press on the chip opens the list of hosts.
2. Read the card of the Run variables. It has `app_greeting` and `app_port`. They come from the `vars:` of the first play of `site.yml`.
3. Change `app_greeting` to another text. Press Enter, or click outside the field. The page writes the value into `playbooks/site.yml`, and a toast shows `written to playbooks/site.yml`. There is no Save button.
4. Read the command in the run panel. It is the command that Pupitre starts. It has one `-e` block with the Run variables. It changes when you type in a field.
5. Click Check. A popup opens, because the hosts use SSH. The popup has the key block.
6. In the key block, choose the key file `pupitre-example-key`. Type the passphrase. The popup shows the type and the fingerprint of the key. The key stays in the page and never goes to the server.
7. Click the confirm button. The popup closes and the run starts.

The run panel shows the output of `ansible-playbook --check --diff`. The header of the run shows `Signing from this page`. **Keep this page open until the run ends.** The page signs each SSH login. A run that loses its page stops after `runner.signer_lost_grace`, which is 10 minutes by default.

The task of the role changes nothing in a Check. It shows the difference: the file `/tmp/pupitre-example.conf` is new, with the text of the template. The run ends with the word `Passed`. The run is in the History tab at once.

## 7. Read the result

- **Run.** The terminal keeps the output until you reload the page, start another run or change the pair.
- **History.** The list has the run, with its status, its hosts and its duration. A click opens the record: the command, the variables, the options and the output. The button `Copy params` copies the variables of the run.
- **Hosts.** The table shows the variables that the playbook uses, for each selected host. A cell names the file and the layer of the value.
- **Details.** The tree shows the files that the pair reads. A click on a variable name opens its file at its line.
- **Rules.** The kebab menu at the right of the header opens the Rules page. It lists the rules of the safe subset of Ansible, the permitted modules and the refused variables.

The example has the key `runner.allow_apply_in_open_mode = false`. So the page refuses an Apply. To start an Apply, read [Access](ACCESS.md) first. In the mode `open`, with `storage.read_only = false`, each person who reaches the page can write each file of the folder, so can change code.

## 8. Stop and clean

Press Ctrl+C in the terminal of Pupitre. The server stops after `server.shutdown_grace` at most. A run in progress ends with the terminal, because the signal reaches its processes. A service unit with `KillMode=process` keeps it alive (see [Operations](OPERATIONS.md)).

To remove the example, delete these files and folders:

```sh
sudo rm -rf /etc/pupitre /var/lib/pupitre /run/pupitre /srv/ansible
sudo userdel pupitre
rm -f "$HOME/pupitre-example-key" "$HOME/pupitre-example-key.pub"
```

On the test hosts, remove the file `/tmp/pupitre-example.conf` and the public key of the example.

## Next steps

- [Configuration](CONFIGURATION.md): the rules of the file and the blocks.
- [Architecture](ARCHITECTURE.md): the folder, the two profiles, the runner and the broker.
- [Access](ACCESS.md): the modes `open` and `authzen`.
- [Operations](OPERATIONS.md): the service, the probes, the stores and the upgrade.
