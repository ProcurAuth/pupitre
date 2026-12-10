#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""The check of the API examples (8.12): compare the answers of the real server with the JSON examples of part 5.

Use: python3 -I scripts/c2-check.py --base http://127.0.0.1:18080 --ops http://127.0.0.1:19090

The server serves the folder tests/fixtures/folder/example-ansible with the profile volume and the mode open.
The check calls each route of tests/api/examples/index.json one time, in an order that fits the state of the server.
It compares the status, the member names and the JSON types of each answer with the example.
A text answer is compared by its content type and the names of its headers.
The check changes the served folder (the edit routes) and starts one run, so serve a copy of the folder.
The exit code is 0 when no difference is found, 1 when there is a difference, and 2 for a failure of the check.
Python standard library only.
"""

import argparse
import base64
import hashlib
import json
import os
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
EXAMPLES = os.path.join(HERE, "..", "tests", "api", "examples")

# The examples name an inventory, a playbook and hosts that the example folder does not hold.
# The check replaces them with the names of tests/fixtures/folder/example-ansible.
PLAYBOOK = "playbooks/ops/restart-service.yml"
HOST_A = "job-eu-01"
HOST_B = "job-us-01"
GROUP = "jobs"


# Members that the tables of part 5 and of 4.35 mark as optional or as state of the run. An absent one is a NOTE.
OPTIONAL = {
    "next", "reason", "started_at", "finished_at", "run_hash", "exit_code", "stats", "kex", "node", "relay",
    "output_truncated", "events_truncated", "key", "channel_hash", "serial", "defines", "role", "path", "message",
    "stop_at",
}


def kind_of(value):
    """The JSON type of a value."""
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "boolean"
    if isinstance(value, int):
        return "integer"
    if isinstance(value, float):
        return "number"
    if isinstance(value, str):
        return "string"
    if isinstance(value, list):
        return "array"
    return "object"


def compare(example, actual, path, out):
    """Add one line to `out` for each difference of member name or JSON type.

    A line starts with `NOTE` when the difference can come from the data of the served folder and not from the
    code: a `null` on one side, an empty array, or an object whose member names are data (hosts, files). A person
    reads each NOTE against the table of the route in part 5.
    """
    ek, ak = kind_of(example), kind_of(actual)
    here = path or "$"
    if ek == "null" or ak == "null":
        if ek != ak:
            out.append("NOTE %s: example %s, answer %s" % (here, ek, ak))
        return
    if {ek, ak} == {"integer", "number"}:
        return
    if ek != ak:
        out.append("%s: example %s, answer %s" % (here, ek, ak))
        return
    if ek == "object":
        missing = [k for k in example if k not in actual]
        extra = [k for k in actual if k not in example]
        if missing and extra and not (set(example) & set(actual)):
            # The member names are data (for example hosts or file paths): compare the values by shape.
            out.append("NOTE %s: the member names are data (example %s, answer %s)" % (here, sorted(example)[:2], sorted(actual)[:2]))
            first = example[next(iter(example))]
            for key, value in actual.items():
                compare(first, value, path + ".*", out)
            return
        for key in missing:
            mark = "NOTE " if key in OPTIONAL else ""
            out.append("%s%s.%s: member in the example, absent in the answer" % (mark, path, key))
        for key in extra:
            mark = "NOTE " if key in OPTIONAL else ""
            out.append("%s%s.%s: member in the answer, absent in the example" % (mark, path, key))
        for key in example:
            if key in actual:
                compare(example[key], actual[key], path + "." + key, out)
    elif ek == "array":
        if example and actual:
            for index, item in enumerate(actual):
                compare(example[0], item, "%s[%d]" % (path, index), out)
        elif example and not actual:
            out.append("NOTE %s: the example has items, the answer is empty" % here)


def dedupe(lines):
    """Give each difference one time, with the array indexes removed, and the count of its copies."""
    seen = {}
    for line in lines:
        key = re.sub(r"\[\d+\]", "[]", line)
        seen[key] = seen.get(key, 0) + 1
    return list(seen.items())


class Client:
    """A small HTTP client. It never follows a redirect and it never raises on a status."""

    def __init__(self, base):
        self.base = base.rstrip("/")

    def call(self, method, path, query=None, body=None, headers=None):
        url = self.base + path
        if query:
            url += "?" + urllib.parse.urlencode(query)
        data = None
        head = dict(headers or {})
        if body is not None:
            data = json.dumps(body).encode("utf-8")
            head.setdefault("Content-Type", "application/json")
        request = urllib.request.Request(url, data=data, method=method, headers=head)
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                return response.status, response.headers, response.read()
        except urllib.error.HTTPError as error:
            return error.code, error.headers, error.read()


def load(name):
    with open(os.path.join(EXAMPLES, name), encoding="utf-8") as handle:
        return json.load(handle)


def substitute(value):
    """Replace the names of the examples with the names of the example folder."""
    if isinstance(value, dict):
        return {k: substitute(v) for k, v in value.items()}
    if isinstance(value, list):
        return [substitute(v) for v in value]
    if isinstance(value, str):
        value = value.replace("playbooks/site.yml", PLAYBOOK)
        if value == "web-01":
            return HOST_A
        if value == "db-01":
            return HOST_B
        if value == "web":
            return GROUP
        return value.replace("web-01,db-01", HOST_A + "," + HOST_B)
    return value


class Check:
    def __init__(self, base, ops, key_body=None):
        self.key_body = key_body if key_body is not None else load_index_body_static("key-put.json")
        self.api = Client(base)
        self.ops = Client(ops)
        self.index = {e["file"]: e for e in load("index.json")["examples"]}
        self.rows = []
        self.etag = None
        self.run_id = None

    def entry(self, name):
        e = self.index[name]
        return e, substitute(e.get("query")), substitute(e.get("body"))

    def record(self, name, status_ok, diffs, note=""):
        self.rows.append((name, status_ok, diffs, note))

    def json_route(self, name, client=None, query=None, body=None, headers=None, path=None, example=None, want=None):
        """Call a route and compare the JSON answer with the example. Return the decoded answer."""
        e, q, b = self.entry(name)
        client = client or self.api
        status, head, raw = client.call(
            e["method"],
            path or e["path"],
            query if query is not None else q,
            body if body is not None else b,
            headers,
        )
        expected = want if want is not None else e["status"]
        diffs = []
        ctype = head.get("Content-Type", "")
        decoded = None
        try:
            decoded = json.loads(raw.decode("utf-8")) if raw else None
        except ValueError:
            diffs.append("the answer is not JSON (content type %s)" % ctype)
        if decoded is not None:
            compare(example if example is not None else load(name), decoded, "", diffs)
        self.record(name, status == expected, diffs, "status %d, expected %d" % (status, expected))
        return status, decoded, head

    def text_route(self, name, client=None, path=None, query=None):
        e, q, _ = self.entry(name)
        example = load(name)
        status, head, raw = (client or self.api).call(e["method"], path or e["path"], query if query is not None else q)
        diffs = []
        ctype = head.get("Content-Type", "")
        if ctype != example["content_type"]:
            diffs.append("content type: example %r, answer %r" % (example["content_type"], ctype))
        for key, value in example["headers"].items():
            if head.get(key) is None:
                diffs.append("header %s: in the example, absent in the answer" % key)
            elif key == "Cache-Control" and head.get(key) != value:
                diffs.append("header %s: example %r, answer %r" % (key, value, head.get(key)))
        self.record(name, status == e["status"], diffs, "status %d, expected %d" % (status, e["status"]))
        return status, head, raw

    def run(self):
        status, session, _ = self.json_route("session.json")
        build = (session or {}).get("build", "")
        self.json_route("tree.json")
        self.json_route("pair.json")
        self.json_route("matrix.json")
        self.json_route("options.json")
        self.json_route("plan.json", query={"inventory": "production", "playbook": PLAYBOOK, "host": HOST_A})
        status, read, _ = self.json_route("file-read.json")
        self.etag = (read or {}).get("etag")
        self.json_route("rules.json")
        self.json_route("seal-key.json")
        # In the mode open, both routes give 404 not_found (5.26). The mode authzen needs a PDP.
        for name in ("well-known-actions.json", "well-known-resources.json"):
            e, q, _ = self.entry(name)
            status, head, raw = self.api.call("GET", e["path"], q)
            code = json.loads(raw.decode("utf-8")).get("error") if raw else None
            self.record(name, status == 404 and code == "not_found", [], "mode open: status %d %s, 5.26 says 404 not_found (the 200 answer needs the mode authzen: NOT RUN)" % (status, code))
        self.json_route("run-list.json")

        # The edit routes. The etag of the example is not the etag of the file: use the live one.
        file_put = load_index_body(self.index, "file-put.json")
        self.json_route("error-conflict.json", body=file_put, headers={"If-Match": '"' + "0" * 64 + '"'}, want=409)
        status, put, _ = self.json_route("file-put.json", headers={"If-Match": '"%s"' % self.etag})
        etag = (put or {}).get("etag", self.etag)
        patch_body = dict(load_index_body(self.index, "file-patch.json"))
        patch_body.update({"expected": "deploy", "value": "deploy", "if_match": etag})
        self.json_route("file-patch.json", body=patch_body)
        self.json_route("files-create.json")

        # Run A is stopped at once. Run B runs to its end: the playbook of the folder fails at its first task.
        e, q, body = self.entry("run-start.json")
        channel = bytes(range(32))
        body["channel_hash"] = hashlib.sha256(channel).hexdigest()
        status, start, _ = self.json_route("run-start.json", body=body, example=load("run-start.json"))
        if status == 201 and isinstance(start, dict) and "id" in start:
            rid = start["id"]
            self.json_route("run-cancel.json", path="/api/runs/%s/cancel" % rid)
            signer = {"channel": base64.b64encode(channel).decode("ascii"), "after": 0, "replies": []}
            self.json_route("run-signer.json", path="/api/runs/%s/signer" % rid, body=signer)
            self.wait_final(rid)
            status, _, raw = self.api.call("POST", "/api/runs", None, body)
            second = json.loads(raw.decode("utf-8")) if raw else {}
            rid = second.get("id") if status == 201 else None
        else:
            rid = None
        if rid:
            record = self.wait_final(rid)
            self.events_route(rid)
            self.text_run_output(rid)
            diffs = []
            if record is not None:
                compare(load("run-record.json"), record, "", diffs)
            self.record("run-record.json", record is not None, diffs, "the record of a finished run")
            diffs = []
            if record is not None:
                for index, item in enumerate(record.get("counts") or []):
                    compare(load("run-counts-item.json"), item, "counts[%d]" % index, diffs)
            self.record("run-counts-item.json", record is not None, diffs, "the items of counts in the record")
            self.json_route("run-list.json", example=load("run-list.json"))
        else:
            for name in ("run-events.json", "run-output.json", "run-record.json", "run-list.json"):
                self.record(name, False, [], "not called: no run to read")

        # The keys of the server store. The request needs a stored key that the page made (11.5): see --key-body.
        key_body = self.key_body
        self.json_route("key-put.json", body=key_body, headers={"If-None-Match": "*"})
        self.json_route("key-list.json")
        self.json_route("key-get.json")
        self.json_route("key-delete.json")

        self.text_route("page-shell.json")
        self.text_route("static-file.json", path="/static/%s/js/main.js" % build)
        for name in ("livez.json", "readyz.json", "metrics.json"):
            self.text_route(name, client=self.ops)

    def events_route(self, rid):
        """Compare each event with the example event of the same kind (the members depend on the kind)."""
        example = load("run-events.json")
        status, head, raw = self.api.call("GET", "/api/runs/%s/events" % rid, {"after": "0", "limit": "100"})
        diffs = []
        actual = json.loads(raw.decode("utf-8")) if raw else {}
        by_kind = {item["kind"]: item for item in example["items"]}
        compare({k: v for k, v in example.items() if k != "items"}, {k: v for k, v in actual.items() if k != "items"}, "", diffs)
        for index, item in enumerate(actual.get("items", [])):
            kind = item.get("kind")
            if kind in by_kind:
                compare(by_kind[kind], item, "items[%d](%s)" % (index, kind), diffs)
            else:
                diffs.append("NOTE items[%d]: the kind %r has no example" % (index, kind))
        self.record("run-events.json", status == 200, diffs, "status %d, expected 200" % status)

    def text_run_output(self, rid):
        example = load("run-output.json")
        status, head, raw = self.api.call("GET", "/api/runs/%s/output" % rid, {"offset": "0", "limit": "65536"})
        diffs = []
        if head.get("Content-Type", "") != example["content_type"]:
            diffs.append("content type: example %r, answer %r" % (example["content_type"], head.get("Content-Type")))
        for key in example["headers"]:
            if head.get(key) is None:
                diffs.append("header %s: in the example, absent in the answer" % key)
        self.record("run-output.json", status == 200, diffs, "status %d, expected 200" % status)

    def wait_final(self, rid):
        record = None
        for _ in range(60):
            status, _, raw = self.api.call("GET", "/api/runs/%s" % rid)
            if status != 200:
                return None
            record = json.loads(raw.decode("utf-8"))
            if record.get("status") in ("passed", "failed", "canceled", "lost"):
                return record
            time.sleep(1)
        return record

    def report(self):
        bad = 0
        notes = 0
        for name, status_ok, diffs, note in self.rows:
            real = [d for d in diffs if not d.startswith("NOTE ")]
            notes += len(diffs) - len(real)
            mark = "ok  " if status_ok and not real else ("note" if status_ok else "DIFF")
            if real:
                mark = "DIFF"
            print("%s %s (%s)" % (mark, name, note))
            for line, count in dedupe(diffs):
                print("       " + line + ("  (x%d)" % count if count > 1 else ""))
            if not status_ok or real:
                bad += 1
        print("c2-check: %d routes compared, %d with a difference (a NOTE is not counted)" % (len(self.rows), bad))
        return bad


def load_index_body_static(name):
    return substitute(load("index.json") and [e for e in load("index.json")["examples"] if e["file"] == name][0].get("body") or {})


def load_index_body(index, name):
    return substitute(index[name].get("body") or {})


def main():
    parser = argparse.ArgumentParser(description="Compare the answers of the real server with the API examples.")
    parser.add_argument("--base", required=True, help="the URL of the main listener")
    parser.add_argument("--ops", required=True, help="the URL of the ops listener")
    parser.add_argument("--key-body", help="a JSON file with the body of the PUT of a stored key (type, public_key, fingerprint, blob)")
    args = parser.parse_args()
    key_body = None
    if args.key_body:
        with open(args.key_body, encoding="utf-8") as handle:
            key_body = json.load(handle)
    check = Check(args.base, args.ops, key_body)
    try:
        check.run()
    except (urllib.error.URLError, OSError, ValueError, KeyError) as error:
        print("c2-check: the check failed: %r" % (error,), file=sys.stderr)
        check.report()
        return 2
    return 1 if check.report() else 0


if __name__ == "__main__":
    sys.exit(main())
