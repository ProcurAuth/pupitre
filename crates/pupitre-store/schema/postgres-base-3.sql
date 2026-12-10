-- SPDX-License-Identifier: MIT OR Apache-2.0
-- The base schema of the profile `postgres`: the number 3 (2.28).
-- Part 1 is the DDL of 2.19 (the files and their versions).
-- Part 2 is the DDL of 2.20 (the run state). Pupitre runs this file in one transaction on an empty store.
-- Pupitre writes `pupitre_meta` after this file: the schema number and the key check (2.27).

-- Each object of the store is in the schema `pupitre` (2.19). `pg_catalog` comes second here, so an
-- unqualified CREATE goes to `pupitre`. Each connection of Pupitre sets `pg_catalog, pupitre` (2.19).
CREATE SCHEMA pupitre;
SET LOCAL search_path = pupitre, pg_catalog;

-- Part 1: the files (2.19).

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

-- Part 2: the run state (2.20).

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
