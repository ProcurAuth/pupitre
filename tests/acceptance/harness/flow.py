# SPDX-License-Identifier: MIT OR Apache-2.0
"""The steps of the page that start a run (5.21, 11.9, 11.11), for the scenarios.

`Flow` does what the page does when the user presses Check or Apply: it reads the session (5.8), unlocks the test key,
makes the channel, seals the vault password when the pair needs one, posts the run request and starts the relay loop
with the answer. The crypto is the code of the page (`page_client.mjs`).
"""
from .client import ApiError
from .page_client import key_policy

INVENTORY = "lab"


class Started:
    """A run that a flow started: the answer of the server and the state of the page for it."""

    def __init__(self, instance, page, answer: dict, request: dict, channel: str, handle: str, key: dict) -> None:
        self.instance = instance
        self.page = page
        self.answer = answer
        self.request = request
        self.channel = channel
        self.handle = handle
        self.key = key
        self.id = answer["id"]

    def client(self):
        return self.instance.client()


class Flow:
    """The page of one lab: a page client process and the key that it unlocked."""

    def __init__(self, lab, page_name: str = "page") -> None:
        self.lab = lab
        self.page = lab.page_client(page_name)
        self.unlocked: dict = {}

    def policy(self, instance) -> dict:
        return key_policy(instance.client().session())

    def unlock(self, instance, key_name: str = "ed25519", passphrase: str = None, page=None) -> dict:
        """Unlock a test key in the key worker of the page (11.4). A second call for the same key gives the same handle."""
        page = page or self.page
        slot = (id(page), key_name)
        if slot not in self.unlocked:
            key = self.lab.keys[key_name]
            reply = page.unlock(key["text"], key["passphrase"] if passphrase is None else passphrase, self.policy(instance))
            self.unlocked[slot] = reply
        return self.unlocked[slot]

    def request(
        self, instance, playbook: str, mode: str, hosts: list, key_name: str = "ed25519", values=None, vault: bool = False,
        page=None, channel: dict = None, vault_password: str = None, seal_key: dict = None, place: str = "page",
    ) -> tuple:
        """Make the run request of the page. It returns the request, the channel and the unlocked key."""
        page = page or self.page
        request = {"inventory": INVENTORY, "playbook": playbook, "mode": mode, "hosts": list(hosts), "vars": [{"name": k, "value": v} for k, v in (values or {}).items()]}
        unlocked = None
        channel = channel or None
        if key_name is not None:
            unlocked = self.unlock(instance, key_name, page=page)
            channel = channel or page.new_channel()
            request["key"] = {"type": unlocked["type"], "public_key": unlocked["publicKey"], "place": place}
            request["channel_hash"] = channel["channel_hash"]
        if vault:
            sealing_key = seal_key or instance.client().seal_key()
            request["sealed"] = page.seal(vault_password or self.lab.vault_password, sealing_key, request)
        return request, channel, unlocked

    def start(
        self, instance, playbook: str, mode: str, hosts: list, key_name: str = "ed25519", values=None, vault: bool = False,
        page=None, sign_delay_ms: int = 0, hold: bool = False, relay: bool = True, vault_password: str = None,
        via=None, expect=(201,),
    ):
        """Start a run on `instance` and start the relay on `via` (default: the same instance).

        The call gives a `Started`, or the `ApiError` answer when `expect` names another status. `via` is the instance
        that the page polls: the profile `postgres` lets it be another instance than the runner node (7.12).
        """
        page = page or self.page
        request, channel, unlocked = self.request(instance, playbook, mode, hosts, key_name, values, vault, page, vault_password=vault_password)
        try:
            answer = instance.client().start_run(request, expect=expect)
        except ApiError:
            raise
        if answer.status != 201:
            return answer
        body = answer.json()
        started = Started(instance, page, body, request, channel["channel"] if channel else None, unlocked["handle"] if unlocked else None, unlocked)
        if relay and key_name is not None:
            self.attach(started, via or instance, sign_delay_ms=sign_delay_ms, hold=hold)
        return started

    def attach(self, started: Started, via, page=None, sign_delay_ms: int = 0, hold: bool = False, after: int = 0) -> None:
        """Start the relay loop of the page for a run (11.8)."""
        page = page or started.page
        limit = via.client().session()["limits"]["max_signatures_per_host"]
        page.start_relay(via.base_url(), started.id, started.channel, started.handle, started.answer, min(limit, 64), after=after, sign_delay_ms=sign_delay_ms, hold=hold)


__all__ = ["Flow", "Started", "INVENTORY", "ApiError"]
