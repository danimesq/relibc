#!/usr/bin/env bash
# Generate a compile-only AArch32 Redox target spec from the pinned Rust target.
#
# This does not install or claim an official Rust target. It lets Cargo select
# target_os=redox dependencies while preserving the ARMv7-A EABI hard-float ABI.

set -euo pipefail

readonly TOOLCHAIN="${RUST_TOOLCHAIN:-nightly-2026-05-24}"
readonly OUTPUT="${1:-target/armv7-unknown-redox.json}"
readonly TMP_FILE="$(mktemp)"
trap 'rm -f "$TMP_FILE"' EXIT

mkdir -p "$(dirname "$OUTPUT")"

echo "[armv7-redox-target] Reading the pinned ARMv7-A hard-float Linux target spec..."
# Cookbook may set RUSTUP_TOOLCHAIN to its target sysroot. The target-spec
# generator needs the pinned host Rust toolchain, so bypass that override.
# The Cookbook prepends its target sysroot to PATH, so `rustc +toolchain` may
# resolve to the compiler binary rather than rustup's command proxy. Invoke
# rustup explicitly to select the pinned host compiler despite that PATH.
env -u RUSTUP_TOOLCHAIN rustup run "$TOOLCHAIN" rustc --print target-spec-json -Z unstable-options \
    --target armv7-unknown-linux-gnueabihf > "$TMP_FILE"

echo "[armv7-redox-target] Applying the Redox/relibc target options..."
jq '
    .["llvm-target"] = "armv7-unknown-redox"
    | .os = "redox"
    | .env = "relibc"
    | .cpu = "cortex-a7"
    | .features = "+v7,+vfp4,+neon,+thumb2"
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
