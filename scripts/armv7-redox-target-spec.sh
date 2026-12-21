#!/usr/bin/env bash
# Generate a compile-only AArch32 Redox target spec from the pinned Rust target.
#
# This does not install or claim an official Rust target. It lets Cargo select
# target_os=redox dependencies while reusing rustc's tested ARMv7-A soft-float ABI.

set -euo pipefail

readonly TOOLCHAIN="${RUST_TOOLCHAIN:-nightly-2026-05-24}"
readonly OUTPUT="${1:-target/armv7-redox.json}"
readonly TMP_FILE="$(mktemp)"
trap 'rm -f "$TMP_FILE"' EXIT

mkdir -p "$(dirname "$OUTPUT")"

echo "[armv7-redox-target] Reading pinned armv7a-none-eabi target spec..."
rustc "+$TOOLCHAIN" --print target-spec-json -Z unstable-options \
    --target armv7a-none-eabi > "$TMP_FILE"

echo "[armv7-redox-target] Applying the Redox/relibc target options..."
jq '
    .os = "redox"
    | .env = "relibc"
    | .["target-family"] = ["unix"]
    | .["dynamic-linking"] = true
    | .["relocation-model"] = "pic"
    | .["has-rpath"] = true
    | .["position-independent-executables"] = true
    | .["relro-level"] = "full"
    | .["has-thread-local"] = true
    | .["crt-static-default"] = true
    | .["crt-static-respected"] = true
    | .["crt-static-allows-dylibs"] = false
' "$TMP_FILE" > "$OUTPUT"

echo "[armv7-redox-target] Wrote $OUTPUT"
