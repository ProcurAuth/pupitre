# SPDX-License-Identifier: MIT OR Apache-2.0
"""The laboratory of the acceptance tests (8.12): images, keys, host containers, instances, PostgreSQL.

Everything that the lab makes is a throwaway container or network with the prefix `pupitre-acc-<run>-`, a folder below
one temporary folder, or a local image with the prefix `pupitre-acc-`. The lab never connects to a real server: the
network of the lab is internal, and the host containers are the only targets. The lab never pulls and never pushes an
image: a build that needs a base image takes a local one.
"""
import hashlib
import os
import secrets
import shutil
import stat
import subprocess
import tempfile
import time

from . import config as cfg
from .client import Client
from .dockerctl import Docker, DockerError, wait_until
from .page_client import PageClient, docker_command
from .secretscan import Secrets

HOST_NAMES = ("host-a", "host-b", "host-c")
HOST_DOMAIN = "hosts.example.invalid"
PG_NAME = cfg.PG_SERVER_NAME
INSTANCE_DOMAIN = "pupitre.example.invalid"
SSH_USER = "deploy"
SEED_MOUNT = "/srv/seed"  # where the lab mounts the seed folder of an instance of the profile `postgres` (2.29)
# The pinned base image of the recipes, and the local images that can stand in for it (Debian 13).
PINNED_BASE = "debian:trixie-slim@sha256:a72b4433de1cf7d6bae0c4cee74d0547f58601a643b3375f070c51600d63b6b2"
LOCAL_BASES = ("debian:trixie-slim", "node:22-trixie-slim")
POSTGRES_IMAGES = ("postgres:18.4-trixie", "postgres:18")
# The key types of the lab: name, the arguments of `ssh-keygen`, the type name of 11.2.
KEY_SPECS = (
    ("ed25519", ["-t", "ed25519"], "ed25519"),
    ("ecdsa256", ["-t", "ecdsa", "-b", "256"], "ecdsa-p256"),
    ("ecdsa384", ["-t", "ecdsa", "-b", "384"], "ecdsa-p384"),
    ("rsa", ["-t", "rsa", "-b", "3072"], "rsa"),
)
KDF_ROUNDS = 16
SIGNING_FIXTURE = "ansible"


def host_address(host: str) -> str:
    """The DNS name of a host container on the private network. It is the `ansible_host` of the inventory."""
    return "%s.%s" % (host, HOST_DOMAIN)


def instance_alias(name: str) -> str:
    return "%s.%s" % (name, INSTANCE_DOMAIN)


def rmtree_force(path: str) -> None:
    """Remove a folder, also when the run copy made its folders read-only (4.10)."""
    for base, dirs, files in os.walk(path):
        for name in dirs + files:
            full = os.path.join(base, name)
            if not os.path.islink(full):
                os.chmod(full, os.stat(full).st_mode | stat.S_IRWXU)
    os.chmod(path, 0o700)
    shutil.rmtree(path)


def sha12(*paths: str) -> str:
    digest = hashlib.sha256()
    for path in paths:
        with open(path, "rb") as handle:
            digest.update(handle.read())
    return digest.hexdigest()[:12]


class Instance:
    """One container of the runner image, and the Pupitre process that runs in it."""

    def __init__(self, lab: "Lab", name: str, profile: str, container: str, folder: str, execute: bool, options: dict) -> None:
        self.lab = lab
        self.name = name
        self.profile = profile
        self.container = container
        self.folder = folder  # on the host; mounted at /var/lib/pupitre
        self.execute = execute
        self.options = options
        self.alias = instance_alias(name)

    # -- the process ----------------------------------------------------------------------------------------------

    @property
    def log_path(self) -> str:
        return os.path.join(self.folder, "logs", "pupitre.log")

    @property
    def pid_path(self) -> str:
        return os.path.join(self.folder, "logs", "pupitre.pid")

    def start(self) -> None:
        """Start `pupitre serve` in the container. `exec` replaces the shell, so the pid file holds the pid of Pupitre."""
        script = "echo $$ > %s/logs/pupitre.pid; exec /opt/pupitre/pupitre serve --config %s 2>>%s/logs/pupitre.log" % (cfg.STATE_DIR, cfg.CONFIG_PATH, cfg.STATE_DIR)
        try:
            os.remove(self.pid_path)
        except FileNotFoundError:
            pass
        self.lab.docker.exec(self.container, ["sh", "-c", script], detach=True)
        wait_until(lambda: os.path.exists(self.pid_path) and os.path.getsize(self.pid_path) > 0, 15, what="the pid file of %s" % self.name)

    def pid(self) -> int:
        with open(self.pid_path, encoding="utf-8") as handle:
            return int(handle.read().strip())

    def alive(self) -> bool:
        try:
            pid = self.pid()
        except (OSError, ValueError):
            return False
        return self.lab.docker.exec(self.container, ["test", "-d", "/proc/%d" % pid], check=False).code == 0

    def signal(self, name: str) -> None:
        """Send a signal to the process of Pupitre only. The children of a run are in their own session (4.21)."""
        self.lab.docker.exec(self.container, ["kill", "-%s" % name, str(self.pid())])

    def kill(self, name: str = "KILL") -> None:
        self.signal(name)
        wait_until(lambda: not self.alive(), 40, what="the end of the process of %s" % self.name)

    def restart(self) -> None:
        """Start the process again with the same files (the restart of 4.31)."""
        self.start()
        self.wait_ready()

    def log_text(self) -> str:
        try:
            with open(self.log_path, encoding="utf-8", errors="replace") as handle:
                return handle.read()
        except OSError:
            return ""

    def ip(self) -> str:
        return self.lab.docker.ip(self.container, self.lab.network)

    def client(self, timeout: float = 30.0) -> Client:
        return Client(self.ip(), self.alias, timeout=timeout)

    def base_url(self) -> str:
        """The base that a page client on the lab network uses."""
        return "http://%s:8080/" % self.alias

    def wait_ready(self, timeout: float = 90.0) -> None:
        """Wait until the ops listener answers `/readyz` with 200 (5.27)."""
        import http.client

        def ready():
            if not self.alive():
                raise RuntimeError("the process of %s ended:\n%s" % (self.name, self.log_text()[-3000:]))
            connection = http.client.HTTPConnection(self.ip(), 9090, timeout=3)
            try:
                connection.request("GET", "/readyz")
                return connection.getresponse().status == 200
            finally:
                connection.close()

        wait_until(ready, timeout, what="/readyz of %s" % self.name)

    def exec(self, command: list, **kwargs):
        return self.lab.docker.exec(self.container, command, **kwargs)

    def write_config(self, **overrides) -> None:
        """Write the configuration file again. The next start reads it (6.1)."""
        self.options.update(overrides)
        with open(os.path.join(self.folder, "pupitre.hcl"), "w", encoding="utf-8") as handle:
            handle.write(self.lab.config_text(self.name, self.profile, self.execute, self.options))


class Lab:
    """The throwaway laboratory of one run."""

    def __init__(self, repo: str, binary: str, run_id: str, log) -> None:
        self.repo = os.path.abspath(repo)
        self.binary = os.path.abspath(binary)
        self.acc = os.path.join(self.repo, "tests", "acceptance")
        self.docker = Docker(run_id, log)
        self.log = log
        self.uid = os.getuid()
        self.gid = os.getgid()
        self.work = tempfile.mkdtemp(prefix="pupitre-acc-%s-" % run_id)
        os.chmod(self.work, 0o755)
        self.network = None
        self.host_image = None
        self.runner_image = None
        self.page_image = None
        self.instances: dict = {}
        self.pages: list = []
        self.postgres_container = None
        self.pg_password = secrets.token_hex(16)
        self.keys: dict = {}
        self.secrets = Secrets()
        self.vault_password = "acc-vault-" + secrets.token_hex(10)
        self.vault_note = "acc-note-" + secrets.token_hex(6)
        self.ansible_python = None
        self.host_keys: dict = {}
        self.pg_ready = False
        self.pg_files = False
        self.sshd_dirty: set = set()

    # -- the images -----------------------------------------------------------------------------------------------

    def _base(self) -> str:
        """The base of the recipes: the pinned image when it is local, else a local Debian 13 image. Never a pull."""
        if self.docker.image_exists(PINNED_BASE):
            return PINNED_BASE
        for candidate in LOCAL_BASES:
            if self.docker.image_exists(candidate):
                self.log("the pinned base image is not local: use %s (a Debian 13 image)" % candidate)
                return candidate
        raise DockerError("no local Debian 13 image for the base of the lab images; pull one with the network, then run again")

    def build_images(self) -> None:
        """Build the local images. The tag holds the hash of the recipe, so a build runs one time for each recipe."""
        images = os.path.join(self.acc, "images")
        self.host_image = "pupitre-acc-host:" + sha12(os.path.join(images, "Dockerfile.host"), os.path.join(images, "sshd-acceptance.conf"))
        self.runner_image = "pupitre-acc-runner:%s-u%d" % (sha12(os.path.join(images, "Dockerfile.ansible"), os.path.join(images, "ansible-constraints.txt")), self.uid)
        base = None
        if not self.docker.image_exists(self.host_image):
            base = base or self._base()
            self.log("build the host image %s" % self.host_image)
            self.docker.build(self.host_image, os.path.join(images, "Dockerfile.host"), images, {"BASE": base})
        if not self.docker.image_exists(self.runner_image):
            base = base or self._base()
            self.log("build the runner image %s" % self.runner_image)
            self.docker.build(self.runner_image, os.path.join(images, "Dockerfile.ansible"), images, {"BASE": base, "RUNNER_UID": str(self.uid)})
        self.page_image = self._page_image()

    def _page_image(self) -> str:
        """The page image of `scripts/page.sh` (Node 22 and the OpenSSH client). The script builds it when it is absent."""
        out = subprocess.run([os.path.join(self.repo, "scripts", "page.sh"), "image"], capture_output=True, text=True, check=False, timeout=1800)
        if out.returncode != 0:
            raise DockerError("scripts/page.sh image failed: %s" % out.stderr.strip())
        return out.stdout.strip().splitlines()[-1]

    # -- the folders and the keys ---------------------------------------------------------------------------------

    def path(self, *parts: str) -> str:
        return os.path.join(self.work, *parts)

    def prepare(self) -> None:
        """Make the binary copy, the SSH keys, the store key, the volume, the database files and the network."""
        os.makedirs(self.path("bin"))
        shutil.copy(self.binary, self.path("bin", "pupitre"))
        os.chmod(self.path("bin", "pupitre"), 0o755)
        self.network = self.docker.network_create("net", internal=True)
        self._make_ssh_keys()
        os.makedirs(self.path("store-key"), mode=0o700)
        self._write_secret(self.path("store-key", "store-key"), secrets.token_hex(32))
        self._make_passwd()
        self._make_volume()
        self.ansible_python = self._find_ansible_python()
        self.pg_files = self.make_pg_files()

    def _tool(self, short: str, image: str, folder: str, command: list, extra: list = None) -> str:
        """Run a throwaway command with one writable folder at /out. Return its output."""
        options = ["--user", "%d:%d" % (self.uid, self.gid), "--network", "none", "--volume", "%s:/out" % folder, "--env", "HOME=/tmp"]
        return self.docker.run_once(short, image, options + (extra or []), command).out

    def _make_ssh_keys(self) -> None:
        keys = self.path("keys")
        os.makedirs(keys)
        passphrase = "acc-pass-" + secrets.token_hex(8)
        self.passphrase = passphrase
        script = ["set -e", "cd /out", "umask 077"]
        for name, args, _ in KEY_SPECS:
            script.append("ssh-keygen -q %s -a %d -N '%s' -C 'pupitre-acc %s' -f key_%s" % (" ".join(args), KDF_ROUNDS, passphrase, name, name))
            script.append("cp key_%s plain_%s && ssh-keygen -q -p -P '%s' -N '' -f plain_%s >/dev/null" % (name, name, passphrase, name))
        for host in HOST_NAMES:
            script.append("mkdir -p hosts/%s && ssh-keygen -q -t ed25519 -N '' -C '%s' -f hosts/%s/ssh_host_ed25519_key" % (host, host, host))
        self._tool("keygen", self._page_image_name(), keys, ["sh", "-c", "; ".join(script)])
        authorized = []
        for name, _, kind in KEY_SPECS:
            with open(self.path("keys", "key_%s" % name), encoding="utf-8") as handle:
                encrypted = handle.read()
            with open(self.path("keys", "plain_%s" % name), encoding="utf-8") as handle:
                plain = handle.read()
            with open(self.path("keys", "key_%s.pub" % name), encoding="utf-8") as handle:
                public = handle.read().strip()
            self.keys[name] = {"name": name, "type": kind, "text": encrypted, "public": public, "passphrase": passphrase}
            self.secrets.add_key(name, encrypted, plain, public)
            authorized.append(public)
            os.remove(self.path("keys", "plain_%s" % name))  # the plain copy stays only in the memory of the harness
        self.secrets.add_text("the passphrase of the test keys", passphrase)
        with open(self.path("keys", "authorized_keys"), "w", encoding="utf-8") as handle:
            handle.write("\n".join(authorized) + "\n")
        lines = []
        for host in HOST_NAMES:
            with open(self.path("keys", "hosts", host, "ssh_host_ed25519_key.pub"), encoding="utf-8") as handle:
                kind, blob = handle.read().split()[:2]
            self.host_keys[host] = (kind, blob)
            lines.append("%s %s %s" % (host, kind, blob))
        os.makedirs(self.path("known"), mode=0o755)
        with open(self.path("known", "known_hosts"), "w", encoding="utf-8") as handle:
            handle.write("\n".join(lines) + "\n")

    def _page_image_name(self) -> str:
        if self.page_image is None:
            self.page_image = self._page_image()
        return self.page_image

    @staticmethod
    def _write_secret(path: str, text: str) -> None:
        """Write a secret file with no line end at the end (6.5) and the mode 0400."""
        with open(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o400), "w", encoding="utf-8") as handle:
            handle.write(text)

    def _make_passwd(self) -> None:
        """The files `passwd` and `group` of the runner containers: the user of the host, so `ssh` finds its home."""
        folder = self.path("etc")
        os.makedirs(folder)
        with open(os.path.join(folder, "passwd"), "w", encoding="utf-8") as handle:
            handle.write("root:x:0:0:root:/root:/bin/sh\npupitre:x:%d:%d:pupitre:%s:/bin/sh\n" % (self.uid, self.gid, cfg.STATE_DIR))
        with open(os.path.join(folder, "group"), "w", encoding="utf-8") as handle:
            handle.write("root:x:0:\npupitre:x:%d:\n" % self.gid)

    def _make_volume(self) -> None:
        """Copy the Ansible fixture and add the vault file. The profile `volume` mounts it, the profile `postgres` imports it."""
        volume = self.path("volume")
        shutil.copytree(os.path.join(self.acc, SIGNING_FIXTURE), volume)
        text = "---\nvault_note: %s\nvault_copy: %s\n" % (self.vault_note, self.vault_password)
        self._vault_encrypt(volume, text)
        self.secrets.add_text("the vault password", self.vault_password)
        self._remove_group_other_write(volume)

    @staticmethod
    def _remove_group_other_write(folder: str) -> None:
        """Take the write bit of the group and of the other users from the folder and each entry (2.29).

        `import-volume` refuses a source that these users can write. The umask of the host user can give the mode 0775.
        """
        for top, dirs, files in os.walk(folder):
            for name in [top] + [os.path.join(top, entry) for entry in dirs + files]:
                if not os.path.islink(name):
                    os.chmod(name, os.stat(name).st_mode & 0o7755)

    def _vault_encrypt(self, volume: str, text: str) -> None:
        script = "umask 077; printf '%s' \"$VAULT_PW\" > /tmp/vp; cat > /tmp/v.yml; /opt/ansible/bin/ansible-vault encrypt --vault-password-file /tmp/vp --output /out/playbooks/vault/vars.yml /tmp/v.yml >/dev/null"
        name = self.docker.name("vault")
        self.docker.containers.append(name)
        self.docker.cmd(
            ["run", "--rm", "--interactive", "--name", name, "--label", "pupitre-acc.run=%s" % self.docker.run_id, "--user", "%d:%d" % (self.uid, self.gid),
             "--network", "none", "--env", "VAULT_PW=%s" % self.vault_password, "--env", "HOME=/tmp", "--volume", "%s:/out" % volume, self.runner_image, "sh", "-c", script],
            input_text=text,
        )

    def _find_ansible_python(self) -> str:
        """The interpreter that `ansible-playbook --version` names (6.15)."""
        out = self._tool("version", self.runner_image, self.path("etc"), ["/opt/ansible/bin/ansible-playbook", "--version"])
        for line in out.splitlines():
            if line.strip().startswith("python version"):
                return line.rsplit("(", 1)[1].rstrip(") \n")
        raise DockerError("ansible-playbook --version has no python version line:\n" + out)

    # -- the hosts ------------------------------------------------------------------------------------------------

    def start_hosts(self, names=HOST_NAMES) -> None:
        """Start the host containers: systemd and sshd, with a pinned host key each. Wait until sshd runs."""
        for host in names:
            options = [
                "--network", self.network, "--network-alias", host_address(host), "--hostname", host,
                "--tmpfs", "/run", "--tmpfs", "/run/lock", "--tmpfs", "/tmp", "--cgroupns", "private",
                "--security-opt", "writable-cgroups=true", "--memory", "512m", "--pids-limit", "512",
            ]
            name = self.docker.create(host, self.host_image, options)
            self.docker.cp_in(self.path("keys", "hosts", host, "ssh_host_ed25519_key"), name, "/etc/ssh/acceptance/ssh_host_ed25519_key")
            self.docker.cp_in(self.path("keys", "authorized_keys"), name, "/etc/ssh/acceptance/authorized_keys")
            self.docker.start(name)
            # systemd starts `sshd` before the keys are there, so the first start fails. Wait for the boot, then restart it.
            wait_until(
                lambda n=name: self.docker.exec(n, ["systemctl", "is-system-running"], check=False).out.strip() in ("running", "degraded"),
                90, what="the boot of %s" % host,
            )
            # `docker cp` keeps the owner of the host user. sshd checks the owner of the files (StrictModes).
            self.docker.exec(name, ["sh", "-c", "chown root:root /etc/ssh/acceptance/* && chmod 0600 /etc/ssh/acceptance/ssh_host_ed25519_key && chmod 0644 /etc/ssh/acceptance/authorized_keys && systemctl restart ssh"], user="0")
        for host in names:
            name = self.docker.name(host)
            wait_until(lambda n=name: self.docker.exec(n, ["systemctl", "is-active", "ssh"], check=False).out.strip() == "active", 90, what="sshd on %s" % host)

    def stop_hosts(self, names=HOST_NAMES) -> None:
        for host in names:
            self.docker.cmd(["rm", "--force", "--volumes", self.docker.name(host)], check=False)

    def reset_hosts(self, names=HOST_NAMES) -> None:
        """Remove the host containers and start them again: a scenario starts with fresh hosts."""
        self.stop_hosts(names)
        self.start_hosts(names)

    def host(self, host: str) -> str:
        return self.docker.name(host)

    def host_file(self, host: str, path: str) -> str:
        return self.docker.exec(self.host(host), ["cat", path]).out

    def host_has_file(self, host: str, path: str) -> bool:
        return self.docker.exec(self.host(host), ["test", "-e", path], check=False).code == 0

    def reset_sshd(self) -> None:
        """Put the setting file of each host that a scenario changed back to empty, and restart its `sshd`."""
        for host in sorted(self.sshd_dirty):
            self.host_sshd_config(host, "")
        self.sshd_dirty.clear()

    def host_sshd_config(self, host: str, text: str) -> None:
        """Put a setting before the lab settings (the first value wins in `sshd_config`) and restart `sshd`."""
        self.sshd_dirty.add(host)
        self.docker.exec(self.host(host), ["sh", "-c", "cat > /etc/ssh/sshd_config.d/05-scenario.conf && systemctl restart ssh"], user="0", input_text=text)
        wait_until(lambda: self.docker.exec(self.host(host), ["systemctl", "is-active", "ssh"], check=False).out.strip() == "active", 30, what="sshd on %s" % host)

    def host_ssh_logins(self, host: str) -> int:
        """The count of accepted SSH logins in the journal of a host."""
        out = self.docker.exec(self.host(host), ["journalctl", "-u", "ssh", "-o", "cat"], check=False).out
        return sum(1 for line in out.splitlines() if line.startswith("Accepted publickey"))

    def host_ssh_journal(self, host: str) -> str:
        return self.docker.exec(self.host(host), ["journalctl", "-u", "ssh", "-o", "cat", "--no-pager"], check=False).out

    # -- PostgreSQL -----------------------------------------------------------------------------------------------

    def _postgres_image(self) -> str:
        for candidate in POSTGRES_IMAGES:
            if self.docker.image_exists(candidate):
                return candidate
        raise DockerError("no local PostgreSQL image (%s); the lab never pulls" % ", ".join(POSTGRES_IMAGES))

    def make_pg_files(self) -> bool:
        """Make the certificates and the account files of the profile `postgres`. It gives False when no PostgreSQL image is local."""
        try:
            image = self._postgres_image()
        except DockerError as error:
            self.log("no PostgreSQL scenario: %s" % error)
            return False
        tls = self.path("pg-tls")
        os.makedirs(tls, mode=0o755)
        script = (
            "set -e; cd /out; "
            "openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.crt -days 2 -subj /CN=pupitre-acc-ca >/dev/null 2>&1; "
            "openssl req -newkey rsa:2048 -nodes -keyout server.key -out server.csr -subj /CN=%s >/dev/null 2>&1; "
            "printf 'subjectAltName=DNS:%s\\nbasicConstraints=CA:FALSE\\nextendedKeyUsage=serverAuth\\n' > server.ext; "
            "openssl x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial -out server.crt -days 2 -extfile server.ext >/dev/null 2>&1; "
            "chmod 644 server.key ca.crt server.crt"
        ) % (PG_NAME, PG_NAME)
        self._tool("certs", image, tls, ["sh", "-c", script])
        os.makedirs(self.path("pg"), mode=0o755)
        self._write_secret(self.path("pg", "username"), "pupitre_owner")
        self._write_secret(self.path("pg", "password"), self.pg_password)
        os.makedirs(self.path("pg-ca"), mode=0o755)
        shutil.copy(os.path.join(tls, "ca.crt"), self.path("pg-ca", "ca.crt"))
        return True

    def start_postgres(self) -> None:
        """Start PostgreSQL with TLS in a container with its data on `tmpfs`. The one account makes the tables."""
        image = self._postgres_image()
        tls = self.path("pg-tls")
        run_script = (
            "set -e; cp /acc/tls/server.crt /var/lib/postgresql/server.crt; cp /acc/tls/server.key /var/lib/postgresql/server.key; "
            "chown postgres:postgres /var/lib/postgresql/server.crt /var/lib/postgresql/server.key; chmod 0600 /var/lib/postgresql/server.key; "
            "exec docker-entrypoint.sh postgres -c ssl=on -c ssl_cert_file=/var/lib/postgresql/server.crt "
            "-c ssl_key_file=/var/lib/postgresql/server.key -c listen_addresses='*' -c fsync=off -c max_connections=200"
        )
        options = [
            "--network", self.network, "--network-alias", PG_NAME, "--tmpfs", "/var/lib/postgresql:size=2g,mode=755",
            "--volume", "%s:/acc/tls:ro" % tls, "--env", "POSTGRES_USER=pupitre_owner", "--env", "POSTGRES_PASSWORD=%s" % self.pg_password,
            "--env", "POSTGRES_DB=pupitre", "--env", "PGDATA=/var/lib/postgresql/data", "--memory", "1g", "--pids-limit", "512",
        ]
        self.postgres_container = self.docker.run("postgres", image, options, ["sh", "-c", run_script])
        wait_until(
            lambda: self.docker.exec(self.postgres_container, ["pg_isready", "-h", "127.0.0.1", "-U", "pupitre_owner", "-d", "pupitre"], check=False).code == 0,
            90, what="PostgreSQL",
        )
        time.sleep(2)  # the entrypoint restarts the server after the first start
        wait_until(
            lambda: self.docker.exec(self.postgres_container, ["pg_isready", "-h", "127.0.0.1", "-U", "pupitre_owner", "-d", "pupitre"], check=False).code == 0,
            60, what="PostgreSQL after its restart",
        )
        self.pg_ready = True

    def psql(self, sql: str) -> str:
        """Run one statement. The tables are in the schema `pupitre`, so the search path names it."""
        return self.docker.exec(
            self.postgres_container,
            ["env", "PGOPTIONS=-c search_path=pg_catalog,pupitre", "psql", "-v", "ON_ERROR_STOP=1", "-U", "pupitre_owner", "-d", "pupitre", "-At", "-c", sql]
        ).out.strip()

    def pg_dump_data(self) -> bytes:
        """All the rows of the store, as text: the search for secrets reads it."""
        result = self.docker.cmd(["exec", self.postgres_container, "pg_dump", "-U", "pupitre_owner", "-d", "pupitre", "--data-only"], check=False, text=False)
        return result.out_bytes

    # -- the instances --------------------------------------------------------------------------------------------

    def allowed_hosts(self, name: str) -> list:
        return [instance_alias(name)]

    def config_text(self, name: str, profile: str, execute: bool, options: dict) -> str:
        return cfg.build(
            profile, self.allowed_hosts(name), execute=execute, ansible_python=self.ansible_python,
            runner_overrides=options.get("runner"), limits=options.get("limits"), sandbox=options.get("sandbox", "landlock"),
            server_overrides=options.get("server"), storage_overrides=options.get("storage"), playbooks_overrides=options.get("playbooks"),
            read_only=options.get("read_only", False),
        )

    def _instance_folder(self, name: str) -> str:
        folder = self.path("inst", name)
        for sub, mode in (("", 0o755), ("runner", 0o750), ("logs", 0o755)):
            os.makedirs(os.path.join(folder, sub), mode=mode, exist_ok=True)
            os.chmod(os.path.join(folder, sub), mode)
        return folder

    def _run_options(self, name: str, profile: str, folder: str, config_file: str, options: dict = None) -> list:
        """The options of the runner container. Three keys of `options` change a mount (all are host folders):
        `volume_dir` replaces the folder of the profile `volume`, `volume_ro` mounts it with the flag `ro`, and
        `seed_dir` is the seed folder of the profile `postgres`: it is mounted with `ro` at `SEED_MOUNT`."""
        extra = options or {}
        ro = lambda src, dst: ["--volume", "%s:%s:ro" % (src, dst)]
        options = ["--network", self.network, "--network-alias", instance_alias(name), "--user", "%d:%d" % (self.uid, self.gid), "--hostname", name]
        options += ["--security-opt", "seccomp=unconfined", "--init"]
        options += ["--tmpfs", "%s:rw,noexec,nosuid,size=64m,mode=0700,uid=%d,gid=%d" % (cfg.SECRETS_DIR, self.uid, self.gid)]
        options += ["--memory", "2g", "--pids-limit", "2048"]
        options += ro(self.path("bin"), "/opt/pupitre")
        options += ro(self.path("store-key"), "/run/secrets/pupitre")
        options += ro(self.path("known", "known_hosts"), cfg.KNOWN_HOSTS_PATH)
        options += ro(config_file, cfg.CONFIG_PATH)
        options += ro(self.path("etc", "passwd"), "/etc/passwd") + ro(self.path("etc", "group"), "/etc/group")
        options += ["--volume", "%s:%s" % (folder, cfg.STATE_DIR)]
        if profile == "volume":
            source = extra.get("volume_dir") or self.path("volume")
            options += ro(source, cfg.VOLUME_PATH) if extra.get("volume_ro") else ["--volume", "%s:%s" % (source, cfg.VOLUME_PATH)]
        else:
            options += ro(self.path("volume"), "/srv/ansible-source")
            if extra.get("seed_dir"):
                options += ro(extra["seed_dir"], SEED_MOUNT)
        if self.pg_files:
            options += ro(self.path("pg"), "/run/secrets/pg") + ro(self.path("pg-ca"), "/run/secrets/pg-ca")
        return options

    def make_instance(self, name: str, profile: str, execute: bool = True, **options) -> Instance:
        """Make a runner container that holds the files of a profile. It does not start Pupitre."""
        folder = self._instance_folder(name)
        config_file = os.path.join(folder, "pupitre.hcl")
        inst = Instance(self, name, profile, None, folder, execute, dict(options))
        inst.write_config()
        container = self.docker.run(name, self.runner_image, self._run_options(name, profile, folder, config_file, options), ["sleep", "infinity"])
        inst.container = container
        self.instances[name] = inst
        return inst

    def run_tool(self, inst: Instance, args: list, check: bool = True, extra: list = None):
        """Run one command of the binary in the container of an instance, with its files."""
        return inst.exec(["/opt/pupitre/pupitre"] + args, check=check)

    def import_volume(self, inst: Instance) -> None:
        """Import the fixture into the store of the profile `postgres` (6.20)."""
        self.run_tool(inst, ["import-volume", "--config", cfg.CONFIG_PATH, "--from", "/srv/ansible-source"])

    def start_instance(self, name: str, profile: str, execute: bool = True, **options) -> Instance:
        inst = self.make_instance(name, profile, execute, **options)
        inst.start()
        inst.wait_ready()
        return inst

    # -- the page -------------------------------------------------------------------------------------------------

    def page_client(self, name: str) -> PageClient:
        """Start a page client container on the lab network."""
        full = self.docker.name(name)
        self.docker.containers.append(full)
        command = docker_command(full, self.docker.run_id, self._page_image_name(), self.network, self.repo, self.uid, self.gid)
        page = PageClient(command, full, self.log).start()
        self.pages.append(page)
        return page

    # -- the end --------------------------------------------------------------------------------------------------

    def close(self) -> list:
        """Remove each container and network of the run and the temporary folder. Return the list of the problems."""
        for page in self.pages:
            try:
                page.kill()
            except Exception:  # a page client that is gone is not a problem
                pass
        problems = self.docker.cleanup()
        try:
            if os.path.isdir(self.work):
                rmtree_force(self.work)
        except OSError as error:
            problems.append("folder %s: %s" % (self.work, error))
        problems += ["left over: " + item for item in self.docker.leftovers()]
        return problems


__all__ = ["Lab", "Instance", "SEED_MOUNT", "HOST_NAMES", "HOST_DOMAIN", "KEY_SPECS", "host_address", "instance_alias", "DockerError"]
