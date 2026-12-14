#!/usr/bin/env bash
# Copyright (c) 2026 TPT Solutions
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Repository policy guard (todo.md Phase 0 and Phase 6):
#   1. No build.rs in this repository.
#   2. No bindgen or naga in the dependency tree.
#   3. Every dependency offers MIT or a permissive licence (Apache-only is rejected).
#   4. Dependency build scripts appear only on scripts/build-script-allowlist.txt.
#
# Usage: scripts/check-policy.sh   (run from the repository root)
# Set PYTHON to choose the interpreter (default: python3).

set -euo pipefail

PY="${PYTHON:-python3}"
fail=0

# 1. build.rs must not exist (excluding the target directory).
build_scripts=$(find . -name build.rs -not -path "./target/*" -not -path "./.git/*")
if [ -n "$build_scripts" ]; then
    echo "FAIL: build.rs is forbidden in this repository:"
    echo "$build_scripts"
    fail=1
fi

# 2. bindgen and naga must not appear in the resolved dependency tree.
for banned in bindgen naga; do
    if cargo tree --workspace -e normal,build,dev -i "$banned" >/dev/null 2>&1; then
        echo "FAIL: '$banned' appears in the dependency tree"
        fail=1
    fi
done

# Dependency metadata, read once.
metadata=$(cargo metadata --format-version 1)
allowlist=$(grep -v '^#' scripts/build-script-allowlist.txt | awk 'NF' | tr '\n' ' ')

# 3 and 4. Licences and build scripts of every dependency (workspace members excluded).
printf '%s' "$metadata" | ALLOWLIST="$allowlist" "$PY" -c '
import json, os, re, sys
permissive = re.compile(r"\b(MIT|BSD|ISC|Zlib|Unicode)")
allowed_build = set(os.environ.get("ALLOWLIST", "").split())
meta = json.load(sys.stdin)
members = set(meta["workspace_members"])
licence_bad, build_bad = [], []
for pkg in meta["packages"]:
    if pkg["id"] in members:
        continue
    lic = pkg.get("license") or "none"
    if not permissive.search(lic):
        licence_bad.append(pkg["name"] + " " + pkg["version"] + " (license: " + lic + ")")
    has_build = any("custom-build" in t["kind"] for t in pkg["targets"])
    if has_build and pkg["name"] not in allowed_build:
        build_bad.append(pkg["name"] + " " + pkg["version"])
if licence_bad:
    print("FAIL: dependencies without an MIT or permissive option:")
    print("\n".join(licence_bad))
if build_bad:
    print("FAIL: dependency build scripts that are not allowlisted:")
    print("\n".join(build_bad))
sys.exit(1 if (licence_bad or build_bad) else 0)
' || fail=1

if [ "$fail" -ne 0 ]; then
    exit 1
fi
echo "Policy checks passed."
