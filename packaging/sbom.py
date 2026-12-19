#!/usr/bin/env python3
"""Emit a CycloneDX SBOM for the Syslumen dependency graph.

Reads `cargo metadata` and prints a CycloneDX 1.5 JSON document on stdout, so a
release can ship it next to the binaries:

    python3 packaging/sbom.py > dist/syslumen-sbom.cdx.json
"""

import json
import subprocess
import sys
import uuid
from datetime import datetime, timezone

# A fixed namespace makes the serial number stable for a given version.
NAMESPACE = uuid.UUID("6f1c1d0e-2a3d-5c4b-9a8e-2d7f4c1b0a9e")


def cargo_metadata() -> dict:
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(out)


def purl(name: str, version: str) -> str:
    return f"pkg:cargo/{name}@{version}"


def component(package: dict) -> dict:
    entry = {
        "type": "library",
        "name": package["name"],
        "version": package["version"],
        "purl": purl(package["name"], package["version"]),
        "bom-ref": purl(package["name"], package["version"]),
    }
    if package.get("license"):
        entry["licenses"] = [{"license": {"id": package["license"].split(" OR ")[0].strip()}}]
    return entry


def main() -> int:
    metadata = cargo_metadata()
    root = next(
        package
        for package in metadata["packages"]
        if package["id"] == metadata["resolve"]["root"]
    )
    resolved = {node["id"] for node in metadata["resolve"]["nodes"]}
    dependencies = sorted(
        (package for package in metadata["packages"] if package["id"] in resolved),
        key=lambda package: (package["name"], package["version"]),
    )
    root_ref = purl(root["name"], root["version"])
    document = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{uuid.uuid5(NAMESPACE, root_ref)}",
        "version": 1,
        "metadata": {
            "timestamp": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "component": {
                "type": "application",
                "name": root["name"],
                "version": root["version"],
                "bom-ref": root_ref,
            },
            "tools": [{"name": "cargo metadata", "version": "1"}],
        },
        "components": [component(package) for package in dependencies],
    }
    json.dump(document, sys.stdout, indent=2)
    print()
    return 0


if __name__ == "__main__":
    sys.exit(main())
