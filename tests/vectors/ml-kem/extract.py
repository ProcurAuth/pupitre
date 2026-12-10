#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Make the vector files of this folder from the two files of the NIST ACVP project.

Use: python3 -I extract.py <folder with the two upstream folders> <commit of ACVP-Server>
The folder has `ML-KEM-keyGen-FIPS203/internalProjection.json` and
`ML-KEM-encapDecap-FIPS203/internalProjection.json`, as the repository ACVP-Server holds them in
`gen-val/json-files/`. The script keeps only the groups of the parameter set ML-KEM-768 and writes
`provenance.json` with the SHA-256 of each upstream file and of each file that it writes.
"""
import hashlib
import json
import pathlib
import sys

SOURCE = "https://github.com/usnistgov/ACVP-Server"
UPSTREAM = {
    "keygen": "gen-val/json-files/ML-KEM-keyGen-FIPS203/internalProjection.json",
    "encapdecap": "gen-val/json-files/ML-KEM-encapDecap-FIPS203/internalProjection.json",
}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def groups(doc, function=None, test_type=None):
    out = []
    for g in doc["testGroups"]:
        if g["parameterSet"] != "ML-KEM-768":
            continue
        if function is not None and g.get("function") != function:
            continue
        if test_type is not None and g["testType"] != test_type:
            continue
        out.append(g)
    return out


def tests(group, keys):
    return [{k: t[k] for k in keys if k in t} for t in group["tests"]]


def main() -> None:
    src = pathlib.Path(sys.argv[1])
    commit = sys.argv[2]
    here = pathlib.Path(__file__).resolve().parent
    raw = {}
    docs = {}
    for name, path in UPSTREAM.items():
        data = (src / pathlib.Path(path).parent.name / "internalProjection.json").read_bytes()
        raw[name] = sha256(data)
        docs[name] = json.loads(data)
    keygen = groups(docs["keygen"], test_type="AFT")
    encap = groups(docs["encapdecap"], function="encapsulation", test_type="AFT")
    decap = groups(docs["encapdecap"], function="decapsulation", test_type="VAL")
    ek_check = groups(docs["encapdecap"], function="encapsulationKeyCheck", test_type="VAL")
    dk_check = groups(docs["encapdecap"], function="decapsulationKeyCheck", test_type="VAL")
    for g in (keygen, encap, decap, ek_check, dk_check):
        assert len(g) == 1
    files = {
        "keygen-768.json": {"upstream": "keygen", "group": "keyGen AFT ML-KEM-768",
                            "tests": tests(keygen[0], ["tcId", "d", "z", "ek", "dk"])},
        "encap-768.json": {"upstream": "encapdecap", "group": "encapsulation AFT ML-KEM-768",
                           "tests": tests(encap[0], ["tcId", "ek", "m", "c", "k"])},
        "decap-768.json": {"upstream": "encapdecap", "group": "decapsulation VAL ML-KEM-768",
                           "tests": tests(decap[0], ["tcId", "dk", "c", "k", "testPassed", "reason"])},
        "ek-check-768.json": {"upstream": "encapdecap", "group": "encapsulationKeyCheck VAL ML-KEM-768",
                              "tests": tests(ek_check[0], ["tcId", "ek", "testPassed", "reason"])},
        "dk-check-768.json": {"upstream": "encapdecap", "group": "decapsulationKeyCheck VAL ML-KEM-768",
                              "tests": tests(dk_check[0], ["tcId", "dk", "testPassed", "reason"])},
    }
    record = {
        "source": SOURCE,
        "commit": commit,
        "upstream_files": {n: {"path": UPSTREAM[n], "sha256": raw[n]} for n in UPSTREAM},
        "files": {},
    }
    for name, body in files.items():
        text = json.dumps(
            {"standard": "FIPS 203", "parameter_set": "ML-KEM-768", "from": body["group"], "tests": body["tests"]},
            indent=1, sort_keys=True) + "\n"
        (here / name).write_text(text, encoding="utf-8")
        record["files"][name] = {"from": UPSTREAM[body["upstream"]], "sha256": sha256(text.encode("utf-8"))}
    (here / "provenance.json").write_text(json.dumps(record, indent=1, sort_keys=True) + "\n", encoding="utf-8")


main()
