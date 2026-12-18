#!/usr/bin/env bash
# The local check: what CI and Lint run, on this machine. Prints one CHECK line and exits 0 only when no step failed
# and none is incomplete. It installs nothing: a missing tool makes its step incomplete. The static tablet binaries
# need the musl targets and cross compilers; where they are missing the step says "ci" (CI builds them) instead of
# failing, as CONTRIBUTING.md records.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
results=()
run() { # name, tool that must exist, command...
    local name="$1" tool="$2"
    shift 2
    if ! command -v "$tool" >/dev/null 2>&1; then
        results+=("$name=incomplete")
        echo "== $name: $tool is not installed"
        return
    fi
    echo "== $name"
    if "$@"; then results+=("$name=ok"); else results+=("$name=fail"); fi
}
run secrets git scripts/check_secrets.sh
run markdown npx npx --yes markdownlint-cli2@0.24.1
run yaml yamllint yamllint --strict -c .yamllint.yaml .
run workflows actionlint actionlint
run shell shellcheck shellcheck scripts/*.sh tests/*.sh
# Lint pins shellcheck; another version here can pass what CI fails (or the other way round), so the line says so
if command -v shellcheck >/dev/null 2>&1; then
    pinned=$(sed -n 's/^ *SHELLCHECK=\([0-9.]*\)$/\1/p' .github/workflows/lint.yml)
    here=$(shellcheck --version | sed -n 's/^version: //p')
    echo "== shellcheck $here here, $pinned in CI"
    [ "$here" = "$pinned" ] || results+=("shellcheck=$here-not-$pinned")
fi
# cargo-deny is built inside CI only (nothing is installed here for it): where it is missing the step says "ci"
if command -v cargo-deny >/dev/null 2>&1; then run deny cargo cargo deny check; else results+=("deny=ci"); fi
run clippy cargo cargo clippy --locked --all-targets -- -D warnings
run tests cargo cargo test --locked
# captured before grep -q reads it, so grep cannot end rustup early under pipefail (SC2337)
targets=$(rustup target list --installed 2>/dev/null)
if command -v aarch64-linux-gnu-gcc >/dev/null 2>&1 && grep -q aarch64-unknown-linux-musl <<< "$targets"; then
    run build cargo scripts/build.sh
else
    results+=("build=ci")
fi
line="CHECK ${results[*]}"
echo "$line"
case "$line" in *=fail*|*=incomplete*) exit 1 ;; esac
