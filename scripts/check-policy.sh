#!/usr/bin/env bash
# Copyright (c) 2026 TPT Solutions
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Repository policy guard (todo.md Phase 0):
#   1. No build.rs anywhere in the repository.
#   2. No bindgen or naga in the dependency tree.
#   3. Every dependency offers MIT or a permissive licence (Apache-only is rejected).
#
# Usage: scripts/check-policy.sh   (run from the repository root)

set -euo pipefail

fail=0

# 1. build.rs must not exist (excluding the target directory).
build_scripts=$(find . -name build.rs -not -path "./target/*" -not -path "./.git/*")
if [ -n "$build_scripts" ]; then
    echo "FAIL: build.rs is forbidden:"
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

# 3. Every package must offer MIT or a permissive licence.
# Workspace members are excluded: they carry this repository's own licence.
cargo metadata --format-version 1 | "${PYTHON:-python3}" -c '
import json, re, sys
permissive = re.compile(r"\b(MIT|BSD|ISC|Zlib|Unicode)")
meta = json.load(sys.stdin)
members = set(meta["workspace_members"])
bad = []
for pkg in meta["packages"]:
    if pkg["id"] in members:
        continue
    lic = pkg.get("license") or "none"
    if not permissive.search(lic):
        bad.append(pkg["name"] + " " + pkg["version"] + " (license: " + lic + ")")
if bad:
    print("FAIL: dependencies without an MIT or permissive option:")
    print("\n".join(bad))
    sys.exit(1)
' || fail=1

if [ "$fail" -ne 0 ]; then
    exit 1
fi
echo "Policy checks passed."
