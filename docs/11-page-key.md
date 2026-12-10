# Pupitre specification, part 11: the SSH key in the page

This part uses ASD-STE100 Simplified Technical English. Part 1 gives the rules of the document.

## 11. The SSH key in the page

### 11.1 Principle

The page signs each SSH user authentication of a run. The server and the runner node never hold a private key in clear. The runner node has no key file and no key setting.

- The private key never leaves the page in clear. The passphrase never leaves the page.
- The page sends to the server only the public key, its type and its place (11.6). The key is an OpenSSH public key line.
- The vault password leaves the page only sealed (11.11).
- The page holds the key in memory for one run. The page asks the key and the passphrase again at each run (11.3).
- The page MUST stay open during a run that connects over SSH (11.12).
- A run whose selected hosts all use the connection `local` needs no key and no channel (10.16, 5.21). Part 12 says when the popup shows the key block (12.9).

The server does not trust the page, and the page does not trust the server. Three checks guard each signature. The signer checks the request and the signature (4.23). The page checks each request again (11.9). The caps of the page limit the number of signatures (11.10).

A run that uses a key goes in these steps:

1. The user chooses a key and types the passphrase (11.3).
2. The key worker opens the key (11.4).
3. The page sends the run request with the public key, the hash of the channel and the sealed inputs (5.21, 11.11).
4. The page polls the signer route (5.22) and signs each valid request (11.8, 11.9).
5. The run ends. The page drops the key and the channel (11.8).

### 11.2 Keys that the page accepts

The page accepts a key of the format `openssh-key-v1` only. It reads the text `-----BEGIN OPENSSH PRIVATE KEY-----`. It refuses a PEM key and each other format. The error tells the user to convert the key with `ssh-keygen -p -a <a> -f <file>`. The value `<a>` is the value of the messages below.

| Item | Rule |
|---|---|
| Ciphers | `none`, `aes256-ctr`, and `aes256-gcm` with the OpenSSH suffix `@openssh.com`. The page refuses each other cipher. With `runner.key_require_passphrase = true` (6.12), the page also refuses the cipher `none`, for a paste and for a file. |
| Key derivation | `bcrypt` with at least `runner.key_min_kdf_rounds` (6.12) and at most 1024 rounds. The page refuses a key file with fewer or more rounds. These rounds apply only to a key file or a paste. A stored blob uses the Argon2id bounds of 11.5. |
| Key types | The types of `runner.key_types` (6.12): `ed25519`, `ecdsa-p256`, `ecdsa-p384`, `rsa`. |
| RSA size | At least `runner.key_rsa_min_bits` (6.12) and at most 4096 bits. |
| Refused types | `ecdsa-sha2-nistp521`, DSA and each `sk-` key. |

The session answer gives the values of `runner.key_types`, `runner.key_rsa_min_bits`, `runner.key_require_passphrase` and `runner.key_min_kdf_rounds` to the page (5.8). The server checks the public key of each run request and of each stored key against `runner.key_types` and `runner.key_rsa_min_bits` (5.21, 5.25). The server cannot check the cipher and the rounds, because it never sees the private key (7.13).

The page shows these messages under the key choice:

- A key with the cipher `none` and `runner.key_require_passphrase = true`: `This key has no passphrase. Add one with: ssh-keygen -p -a <a> -f <file>`
- A key file with fewer rounds than `runner.key_min_kdf_rounds`: `This key uses <n> rounds. Pupitre needs <min> or more. Protect it again with: ssh-keygen -p -a <a> -f <file>`
- A key file with more than 1024 rounds: `This key uses more than 1024 rounds. Protect it again with: ssh-keygen -p -a <a> -f <file>`

In each command, `<a>` is 100, or the value of `runner.key_min_kdf_rounds` when it is above 100. So the command gives a key that the page accepts.

The page signs with these algorithms only:

- `ssh-ed25519` for an Ed25519 key.
- `ecdsa-sha2-nistp256` and `ecdsa-sha2-nistp384` for an ECDSA key.
- `rsa-sha2-512` or `rsa-sha2-256` for an RSA key.

The page never signs with `ssh-rsa`, because this algorithm uses SHA-1.

**Checks after the parse.** The two `checkint` values of the key file MUST be equal. The public values in the private section MUST be equal to the public key of the file. For a key with a passphrase, each failure of these checks shows the one message `Wrong passphrase`. So the message gives no oracle. For a key with the cipher `none`, a failure shows an error that says that the key is not valid.

**Input hygiene.** The key text field has no autocomplete and no spell check. The page clears the field and the file input after the page reads them. The page prefers the file choice to a paste, because a pasted key stays in the clipboard history.

### 11.3 The key block

Part 12 owns the layout of the Check and Apply popups (12.9). This section owns the parts and the rules of the key block.

- **Choice of the key.** The user chooses a stored key of any place (11.6), or pastes a key, or chooses a key file. A paste or a file gives a key of the place `page`.
- **Passphrase field.** The field shows for each stored key and for each key with a cipher. A key with the cipher `none` shows no field, because the page accepts it only with `runner.key_require_passphrase = false` (11.2). The text of the field says that the passphrase stays in the page.
- **Line about the key.** The block says: `The key never leaves this page in clear. This page signs. Keep it open until the run ends.`
- **Vault password field.** The field shows when the pair needs a vault password (10.18). Its text says: `Sent sealed to the runner for this run only. Never stored in clear.`
- **Store the key.** The box shows for a pasted key and for a key file, when one place or more is open (11.6). The box is off at the start. When the box is on, the user gives a name and a place.
- **Name of a stored key.** The name follows the rule of 2.1.
- **Place.** The choice shows only the open places (11.6). The start value is `this browser` when it is open, else `server (encrypted)`. With one open place, the block shows its name and no choice.
- **Badge.** When the box is on, the block shows the badge `Argon2id + AES-256-GCM` and the tooltip `The passphrase protects the stored key.`

A key without a passphrase cannot be stored. With `runner.key_require_passphrase = true`, the page refuses such a key at once (11.2). With `false`, the run can use it, and the box `Store the key` does not show for it.

When the box is on, the page makes the stored key (11.5) and stores it when the user confirms. A store error shows in the popup. The run then does not start. The user can clear the box and confirm again.

The page asks the key and its passphrase at each run that has an SSH host, for a Check and for an Apply alike. The page never keeps an unlocked key or a passphrase after the run ends.

### 11.4 Unlock

The key worker is a module worker. It does the slow work and it holds the key. The main thread sends the key text or the stored blob and the passphrase to the worker.

1. For a key of the format `openssh-key-v1` with a passphrase, the worker runs `bcrypt_pbkdf`, then decrypts the private section.
2. For a stored key, the worker reads the header, then runs Argon2id, then decrypts the record (11.5).
3. The worker makes a non-extractable `CryptoKey` from the private values.
4. The worker overwrites the raw bytes of the private key. This is best effort, because JavaScript cannot guarantee it.
5. The worker gives the public key and its fingerprint to the main thread.

The popup shows the public key type and the fingerprint. The fingerprint has the form `SHA256:` and the Base64 text of the SHA-256 of the public key blob, without padding.

The page sends only the public key and its type with the run request (5.21). The public key is the type and the Base64 key, with one space and no comment. The page drops the comment before the request. The page never sends a private value.

The `CryptoKey` stays in the worker. No global variable of the page holds a reference to it. The worker also holds the state that 11.9 and 11.10 need, so that a script of the main thread cannot skip a check.

### 11.5 The stored-key format

A stored key is one blob. The blob has version 1. The same bytes go to the server and to the browser storage (11.6). The page makes and reads the blob. The server reads only the header.

```text
header = magic | version | kdf | m | t | p | salt | aead | name_len | name | fingerprint | created_at
blob   = header | nonce | ciphertext
record = type | container | comment
```

| Field | Size | Meaning |
|---|---|---|
| `magic` | 4 bytes | The bytes `PUPK` |
| `version` | 1 byte | `1` |
| `kdf` | 1 byte | `1`: Argon2id |
| `m` | 4 bytes | Memory in KiB, big-endian |
| `t` | 1 byte | Number of passes |
| `p` | 1 byte | Number of lanes |
| `salt` | 16 bytes | Random bytes |
| `aead` | 1 byte | `1`: AES-256-GCM |
| `name_len` | 1 byte | Length of `name` in bytes |
| `name` | `name_len` bytes | The key name in UTF-8 (2.1) |
| `fingerprint` | 32 bytes | SHA-256 of the public key blob |
| `created_at` | 8 bytes | Seconds since 1970-01-01 UTC, big-endian |
| `nonce` | 12 bytes | Random bytes |
| `ciphertext` | the rest | AES-256-GCM of the record, then the 16-byte tag |
| `type` | 1 byte | `1` Ed25519, `2` ECDSA P-256, `3` ECDSA P-384, `4` RSA |
| `container` | SSH string | The `openssh-key-v1` container of the key, with the cipher `none` |
| `comment` | SSH string | The comment of the key, in UTF-8 |

The header is in clear. It is also the AAD of the AES-256-GCM call. An SSH string is a 4-byte big-endian length and the bytes.

**Derivation.**

- `KEK = Argon2id(NFC(passphrase) as UTF-8, salt, m, t, p)`, 32 bytes.
- `DEK = HKDF-SHA256(KEK, salt = SHA-256(header), info = "pupitre-key-v1")`, 32 bytes.
- The page encrypts the record with AES-256-GCM, the key `DEK`, the nonce and the header as AAD.

**Parameters.** At creation the page uses m = 65536 KiB, t = 3 and p = 1. At read the page accepts m from 19456 to 262144 KiB, t from 2 to 10, and p = 1. The page refuses a header outside these bounds. So a server cannot make the page freeze or use a weak derivation.

**What the record holds.** The record holds the decrypted OpenSSH key. The page encrypts it again under the passphrase that the user typed. So an attacker who holds the blob must break Argon2id, not the cheaper layer of `bcrypt`.

**Checks at read.** The page makes these checks in this order. A failure of the checks 1 to 3 gives its own error. A failure of the checks 4 to 6 gives the one message `Wrong passphrase`.

1. The blob has 8 KiB or fewer. The magic, `version`, `kdf` and `aead` are valid.
2. The bounds of the parameters hold.
3. The `name` of the header is the name that the page asked for.
4. The AES-256-GCM tag is valid.
5. The record parses and the container has the cipher `none`.
6. The SHA-256 of the public key blob of the container is equal to `fingerprint`.

The server also reads the header. It refuses a blob that fails the checks 1 and 2 with `invalid_key` (5.25). It also refuses a blob with a wrong `name`, which is not the name of the route. The server refuses a `created_at` that is more than 300 s after the server time. It also refuses a header whose `fingerprint` is not the SHA-256 of the public key of the request (5.25). The server never reads the body.

A blob has no passphrase change. The user deletes the key and stores it again.

### 11.6 The two storage places

A stored key has one place. A place is `server (encrypted)` or `this browser`. The blob is the same in both places.

**Open places.** `runner.server_key_store` opens `server (encrypted)`, and `runner.browser_key_store` opens `this browser` (6.12). The session gives both values (5.8). The page offers, lists and uses only the open places. With no open place, the page stores no key, and a key serves one run only: a paste or a file.

- **`server (encrypted)`.** The page sends the blob with `PUT /api/keys/{name}` (5.25). The store keeps it (2.24). Another browser and a phone can use the key.
- **`this browser`.** The page keeps the blob in the IndexedDB of the page origin. The blob never goes to the server. The user loses it when the browser data is cleared. Another browser does not have it.

With `runner.enabled = false` or `runner.browser_key_store = false`, the page keeps no blob in IndexedDB. When the page loads the session, it deletes each blob of `this browser` at once, before it shows a key list. With `runner.server_key_store = false`, the server holds no blob, and the routes of 5.25 give `404 not_found` (2.24).

The page keeps with each blob of `this browser` the clear fields of the key: its type, its public key and its fingerprint. The server list gives the same fields for a server key (5.25).

**One list.** The key list of the page merges the open places. A name that exists in both places shows twice, each time with its place. The page keeps the place when the user chooses a row.

**Age.** A blob lives at most `runner.stored_key_max_age` (6.12) after its `created_at`. The session answer gives the value (5.8). The page deletes an older blob of `this browser` when it loads the list, and it never uses it. The server refuses an older server blob and deletes it (2.24). The server uses the time of its row (5.25), not the time of the header.

**Count.** The server keeps at most `limits.max_stored_keys` blobs (6.14). The page keeps at most 64 blobs in `this browser` (7.10). At a cap, the page shows the error and stores nothing.

The place goes to the run record as the member `key` (4.35). The place of a pasted key or of a key file is `page`.

### 11.7 Manage saved keys

The dialog of the kebab menu lists the stored keys of the open places (11.6, 12.16). A row has the name, the type and the place. Each row has the button `Delete`. With no open place, the kebab menu has no item for the dialog.

- The list of the server keys needs the action `key.read`. A delete of a server key needs `key.write` (3.9, 5.25).
- When the list of the server keys fails with `forbidden`, the dialog shows only the keys of `this browser`.
- A delete of a key of `this browser` needs no action. It removes the IndexedDB record.
- In the mode `open` with `runner.server_key_store = true`, each visitor can list and delete the server keys (3.22). A visitor cannot use a key without its passphrase.

The dialog never shows a blob, a private value or a passphrase.

### 11.8 The relay loop of the page

The relay carries the sign requests of the runner node to the page, and the signatures back (4.24). The page does its part with the signer route (5.22).

**Channel.** The page makes the channel for each run that needs a key: 32 random bytes from `crypto.getRandomValues`. The tab keeps it in `sessionStorage`, in clear. The run request carries only its SHA-256 (5.21). The server keeps only the hash (4.24).

**Poll.** The page sends `POST /api/runs/{r}/signer` with the channel, `after` and the replies. The server holds the poll for at most 25 s (5.22). The answer gives the new requests and the relay state.

- The page makes one poll at a time for each run. It makes a new poll after each answer.
- After a network error the page waits 2 s, then polls again.
- A reply gives the number `n` of the request and the signature, or a refusal code (11.9).
- The page signs the requests in the order of `n`.
- On `wrong_channel` or `run_finished`, the page stops the loop of that run (5.22).
- On the relay state `done`, the page drops the key and the channel, and it shows the end of the run.

**While a run is live.** The page holds the screen wake lock and a Web Lock for each live run of the tab. It also sets a `beforeunload` guard, which asks the user to stay on the page. The page releases them when the run ends.

**Keep the run.** The page keeps these items with the channel in `sessionStorage`.

- The hosts, the users and `max_signatures` of the start answer (5.21).
- The number of signatures of each host and of the run.
- The last `n`.
- The fingerprint of the key of the run.

So a reload does not reset them (11.12).

### 11.9 What the page signs and what it refuses

The page signs one form: the data of an SSH user authentication with a public key (RFC 4252 section 7).

```text
string   session identifier H
byte     50
string   user name
string   "ssh-connection"
string   "publickey"
boolean  TRUE
string   algorithm name
string   public key blob
```

The page checks the data against the run that the request names. When a check fails, the page does not sign. It replies with the refusal code of the check. The page makes the checks in the order of the table.

| Code | Check |
|---|---|
| `not_userauth` | The data is not exactly the form above. H has 32, 48 or 64 bytes. No byte follows the last field. The service is `ssh-connection`. The method is `publickey`. The boolean is true. |
| `wrong_user` | The user name is not the SSH user of that host in the run answer (5.21). |
| `wrong_key` | The public key blob is not the blob of the key of the run. Or the algorithm is not one that 11.2 permits for this key, or it is `ssh-rsa`. |
| `unknown_run` | The run is not a run that this tab started. |
| `host_not_approved` | The host that the request names is not one of the selected hosts of the run. |
| `replay` | `n` is not above the last `n`, or the page already signed the same H for this run. |
| `cap_reached` | The page reached a cap of 11.10. |

The code `host_not_approved` is a display and a count. It is not a proof. The page cannot know which machine answers on the connection that the runner opened (7.11).

The runner passes a refusal code to the signer as `RELAY_REFUSED` (4.24). The page refuses a request and goes on. A refusal does not stop the loop.

**The signature.** The worker encodes the signature as an SSH signature blob: the algorithm name and the signature bytes, each as an SSH string.

- Ed25519: the 64 bytes of the signature.
- ECDSA: WebCrypto gives `r` then `s` in the IEEE P1363 form. The worker converts them to two SSH `mpint` values.
- RSA: `RSASSA-PKCS1-v1_5` with SHA-512 gives `rsa-sha2-512`. With SHA-256 it gives `rsa-sha2-256`. The data names the algorithm.

The signer verifies each signature with the public key of the run before it gives the signature to the broker (4.23).

### 11.10 The caps of the page

The worker counts the signatures of each run. It stops to sign when a count reaches a cap. It then replies `cap_reached` to each request. Each later SSH connection of the run then fails, and Ansible marks its host `unreachable` (4.22). The run header shows the cap with a red dot and the text `Signing stopped: a cap is reached` (12.10).

| Cap | Value |
|---|---|
| For each run | `max_signatures` of the run answer, at most 64 times the number of selected hosts |
| For each host | `limits.max_signatures_per_host` (6.14), at most 64 |
| For each second | 20 |

The run answer gives `max_signatures` (5.21). It is the number of SSH hosts of the run (4.23) times `limits.max_signatures_per_host`.

The cap for each second does not stop the page. The worker holds an extra request until the next second starts. The runner bounds the number of requests that wait for a signature, so this wait is bounded (4.24).

### 11.11 Sealed inputs

The vault password of a run is the only sealed input. The page seals it in both profiles. In the profile `volume`, the sealed blob stays in memory (4.9). The runner node opens it, and it deletes it before the child starts.

The page seals to the seal key of `GET /api/seal-key` (5.24). The answer gives the key id and the X25519 public key. Pupitre never stores the password in clear.

1. The page makes an ephemeral X25519 key pair `(esk, epk)`.
2. The page computes `ss = X25519(esk, seal public key)`.
3. The page computes `key = HKDF-SHA256(ss, salt = epk || seal public key, info = "pupitre-seal-v1")`, 32 bytes.
4. The page encrypts the password in UTF-8 with AES-256-GCM, the key `key` and a random 12-byte nonce. The ciphertext ends with the tag of 16 bytes.
5. The page sets the AAD to the 32 bytes of the SHA-256 of the canonical form (2.9) of one object. The members are `channel_hash`, `hosts`, `inventory`, `key`, `mode`, `playbook`, `seal_key_id` and `vars`. `key` has the members `type`, `public_key` and `place`. The values are the values of the run request. `seal_key_id` is the `key_id` of the sealed member. A member that the run request does not have is absent from the object.

The object of the AAD holds the hash of the channel and the seal key id. It does not hold the sealed member. The runner node makes the same object from the run record (4.35) and the id of its current seal key (4.9). From the member `key` of the record, the object takes `type`, `public_key` and `place` only. So a sealed password fits only one run with these members, and only one time (4.9).

The run request carries `{key_id, epk, nonce, ciphertext}` (5.21). The page omits it when the pair needs no vault password.

**Length.** A password with fewer than 8 bytes is refused in the page. The page counts the bytes after it removes the ASCII white space at the two ends, as the runner does (4.9). The runner refuses it again with the reason `secret_too_short` (4.28).

**Other seal key.** The seal key changes at each start of the runner node and at each take of the lease (4.7). The run request then gets the code `seal_key_changed` (5.4). The page fetches the seal key again and seals again, one time. A second failure shows the error and the run does not start.

**Time.** In the profile `postgres`, the sealed blob lives at most `runner.input_ttl` (6.12). After this time the run fails with the reason `inputs_expired`. 7.12 gives the threats of the sealed inputs.

The page uses only native WebCrypto for the seal: X25519, HKDF-SHA256 and AES-256-GCM.

### 11.12 A lost page, a reload, other tabs

**Lost page.** When no poll comes, the relay is `detached` (4.24). The open SSH connections of the run go on. The broker waits to open new connections. After `runner.signer_lost_grace` (6.12) the run stops with the reason `signer_lost` and the status `canceled`. Ansible can mark a host `unreachable` while it waits for a signature. `runner.ssh_sign_timeout` (6.12) bounds each wait.

**Reload of the same tab.** The page reads the channel and the items of 11.8 from `sessionStorage`. The page reads the run record (5.19). The SHA-256 of the channel MUST be `channel_hash` of the record. The `hosts` and the `users` of the record MUST be the kept items. The `key` of the record MUST have the kept fingerprint. Else the page drops the channel, stops the relay and shows an error, and the tab only watches the run.

When the checks pass, the page asks the key and the passphrase again. The unlocked key MUST have the fingerprint of the member `key` of the run. Then the page polls again and does not ask the vault password again. Before the checks pass, `Reconnect` shows an error and does nothing. When the read of the record fails on the network, the tab keeps the Web Lock and reads the record again.

**Duplicated tab.** A browser copies `sessionStorage` when the user duplicates a tab. A tab that gets a channel from `sessionStorage` asks the Web Lock of the run with `ifAvailable`. When another tab holds the lock, the tab drops the channel and only watches the run.

**Crash or discarded tab.** The channel is gone. Nothing can sign for the run. Only `Stop` or `signer_lost` ends it.

**Other tabs.** Another tab can watch the run and can stop it. It cannot sign. It shows `Signing is done by the page that started the run.`

**Two runs from one tab.** Each run has its own channel and its own key handle. The user unlocks a key for each run.

### 11.13 Phones and hidden tabs

A phone can run the page. The result is best effort.

- The wake lock and the Web Lock lower the risk that the browser freezes the tab.
- The page shows a warning when the tab becomes hidden during a live run. The text says that the run needs the page.
- A browser can freeze or discard a hidden tab. The run then holds, and after `runner.signer_lost_grace` it stops (11.12).
- Argon2id with m = 65536 KiB can be slow on an old phone. The cost is not measured.
- Use a desktop browser for a long Apply.

### 11.14 Plain HTTP

`crypto.subtle` exists only in a secure context: HTTPS, or `localhost`. Pupitre has no TLS on its listeners (5.1). The edge makes the TLS. 7.2 asks for HTTPS at the edge.

When the page has no `crypto.subtle`, the key block shows a message that says that the page needs HTTPS. Check and Apply that need a key or a vault password are off. A run that needs neither can start.

### 11.15 The code of the page key

The code of the page key is plain JavaScript in the folder `web/js/lib/keybox/`. It has no bundler step.

| Module | Job |
|---|---|
| `openssh.js` | The parser of `openssh-key-v1`, the checks of 11.2 |
| `bcrypt_pbkdf.js` | The own port of `bcrypt_pbkdf` |
| `ssh_sig.js` | The validator of 11.9 and the encoder of the signature |
| `key_vault.js` | The stored-key format of 11.5 |
| `seal.js` | The seal of 11.11 |
| `relay.js` | The relay loop of 11.8 |
| `key_worker.js` | The module worker of 11.4 |

One vendored, pinned JavaScript file gives Argon2id. It is a tree-shaken build of `@noble/hashes`. 8.9 gives its provenance record and the hash check of the CI. The page uses no WebAssembly and no other library.

The `CryptoKey` and the validator live in the worker. No global variable holds a reference to the key. The Content Security Policy does not change for the page key (7.5).

### 11.16 Tests

The tests of the page key run in the release tests (8.12).

**Vectors.**

- Argon2id with the vectors of RFC 9106.
- HKDF-SHA256 with the vectors of RFC 5869.
- `bcrypt_pbkdf` with published vectors. A key made by `ssh-keygen -a N` must open with the same passphrase.
- The encoding of a signature for each key type. The Rust code of the signer verifies it with `ring`.
- The stored-key format: a round trip, a wrong passphrase, and a change of each byte of the header and of the body. Each change MUST fail.
- The seal: a round trip from JavaScript to Rust, a wrong AAD and a wrong key id.
- The validator: it accepts the exact form of 11.9. It refuses each mutation of the user, the service, the method, the boolean, the algorithm, the public key blob and the length of H. It refuses an extra byte after the last field.

**Parse cases.** Keys from `ssh-keygen` of each type, with the ciphers `aes256-ctr`, `aes256-gcm` and `none`, and with 16, 64 and 256 rounds, with `runner.key_require_passphrase = false` and `runner.key_min_kdf_rounds = 16`. Refused cases: a wrong passphrase, another cipher, a PEM key, an RSA key of 2047 and of 4097 bits, and more than 1024 rounds. Also refused: the cipher `none` with `runner.key_require_passphrase = true`, and 16 rounds with `runner.key_min_kdf_rounds = 64`. Each refusal shows its message of 11.2.

**Integration with a real `sshd`.** The tests use a real OpenSSH server, the real broker and the real Ansible.

- A Check and an Apply reach a host with a key. A search in the database, the run folder, the logs and the process data finds neither the key in clear nor the passphrase.
- Each key type signs: `ssh-ed25519`, the ECDSA types and `rsa-sha2-512`.
- A run with many hosts keeps each count below its cap.
- The page closes, the run holds, the page reconnects. A second run ends with `signer_lost` after the grace.
- The vault password reaches the playbook. The scrubber removes it from the output and the events.
- A stored key: store, list, unlock in another tab and in another browser, delete.
- Each pair of `runner.server_key_store` and `runner.browser_key_store`: the page offers only the open places. With `runner.browser_key_store = false`, a blob of `this browser` from an earlier load is gone after the load. With both `false`, a pasted key runs and nothing is stored.
- In the profile `postgres`, the page uses one instance and the runner node is another instance.
- A restart of the runner node during a run.
- An `sshd` with a `LoginGraceTime` shorter than the latency of the page.
- A real Ansible, with the relay `detached`, shows what happens to a host that waits.

**Adversarial cases.**

- The server asks for a signature for a host that is not a selected host.
- The server asks for more signatures than a cap.
- The data is not a user authentication: a raw challenge, a message of another protocol, or a message with a 16-byte session identifier.
- A replay of H. A wrong `n`.
- A reply from a browser that has no channel. A garbage signature.
- The server swaps the sealed blob between two runs.
- A stored-key header with a weak derivation, and a swap of two stored blobs.
- Two pollers for one run.
- A tab that is a copy of the tab of a live run holds no channel after it loads.
- A reload after the server changes the hosts or the users of the run record. The page stops the relay.
- A sealed blob that the runner node already opened.
- A script in the page looks for the `CryptoKey` in the global scope and finds none.
- The headers of the page have no `wasm-unsafe-eval`.
- A flood of relay rows.
- A key file with a huge number of rounds or a huge size.
- A vault password with fewer than 8 bytes.
- A malicious host sends a second user authentication or a key exchange with a short H.
