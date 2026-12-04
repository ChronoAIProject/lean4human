"""Require a scheduled production proof for each declared Rust unit."""
import json
import sys
from pathlib import Path


def missing_proofs(projects, filemap):
    units = [(p, p["test_project"]) for p in projects["projects"]
             if p["kind"] == "production" and p["language"] == "rust"]
    units.extend((s, s["test_script"]) for s in projects["scripts"]
                 if s["language"] == "rust" and "test_script" in s)
    for unit, test in units:
        target = "test:" + test
        operations = set(filemap["execution_plans"].get(target, {}).get("operations", []))
        verified = {a["operation"] for a in unit["actions"].values() if a["tool"] == "verus"}
        project_edge = {"kind": "runtime-input", "to": "project:" + unit["id"]}
        test_edge = {"kind": "test-execution", "to": target}
        for file in filemap["files"]:
            if file["owner"] != unit["id"] and project_edge not in file["edges"]:
                continue
            proof = file.get("verification", {})
            if file["surface"] == "product" and test_edge in file["edges"] and proof.get("role") == "program":
                if any(root["operation"] in verified & operations for root in proof["roots"]):
                    break
        else:
            yield unit["id"]


def read(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


if __name__ == "__main__":
    registries = read(".chrono-harness/config.json")["registries"]
    missing = list(missing_proofs(read(registries["projects"]), read(registries["filemap"])))
    for unit in missing:
        print(f"{unit}: register a production Verus root and schedule its operation in the Rust test plan "
              "(see .chrono-harness/USAGE.md#rust-verus)", file=sys.stderr)
    sys.exit(bool(missing))
