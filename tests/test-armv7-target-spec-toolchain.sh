#!/usr/bin/env bash
# Verify the ARMv7 target-spec generator invokes pinned rustc through rustup.
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"

# This mock verifies every rustup argument and returns a minimal valid Linux
# target spec for the generator to transform.
cat > "$work/bin/rustup" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
{
    printf 'RUSTUP_TOOLCHAIN=%s\n' "${RUSTUP_TOOLCHAIN-<unset>}"
    for arg in "$@"; do
        printf 'ARG=%s\n' "$arg"
    done
} > "$RUSTUP_CALL_LOG"

[[ "${1-}" == run ]]
[[ "${2-}" == "$EXPECTED_TOOLCHAIN" ]]
[[ "${3-}" == rustc ]]
[[ "${4-}" == --print ]]
[[ "${5-}" == target-spec-json ]]
[[ "${6-}" == -Z ]]
[[ "${7-}" == unstable-options ]]
[[ "${8-}" == --target ]]
[[ "${9-}" == armv7-unknown-linux-gnueabihf ]]

cat <<'JSON'
{
  "llvm-target": "armv7-unknown-linux-gnueabihf",
  "os": "linux",
  "env": "gnu",
  "cpu": "generic",
  "features": "+v7"
}
JSON
MOCK
chmod +x "$work/bin/rustup"

# A direct rustc call must fail loudly, even though it is first on PATH.
cat > "$work/bin/rustc" <<'MOCK'
#!/usr/bin/env bash
printf 'direct rustc invoked: %s\n' "$*" > "$DIRECT_RUSTC_LOG"
exit 99
MOCK
chmod +x "$work/bin/rustc"

toolchain="nightly-2026-05-24"
PATH="$work/bin:$PATH" \
RUSTUP_CALL_LOG="$work/rustup-call.log" \
DIRECT_RUSTC_LOG="$work/direct-rustc.log" \
EXPECTED_TOOLCHAIN="$toolchain" \
RUSTUP_TOOLCHAIN="must-not-leak" \
RUST_TOOLCHAIN="$toolchain" \
bash "$repo_root/scripts/armv7-redox-target-spec.sh" "$work/target.json"

grep -Fxq 'RUSTUP_TOOLCHAIN=<unset>' "$work/rustup-call.log"
for value in \
    'ARG=run' \
    "ARG=$toolchain" \
    'ARG=rustc' \
    'ARG=--print' \
    'ARG=target-spec-json' \
    'ARG=-Z' \
    'ARG=unstable-options' \
    'ARG=--target' \
    'ARG=armv7-unknown-linux-gnueabihf'
do
    grep -Fxq "$value" "$work/rustup-call.log"
done
[[ ! -e "$work/direct-rustc.log" ]]
jq -e '
    .["llvm-target"] == "armv7-unknown-redox"
    and .os == "redox"
    and .env == "relibc"
    and .cpu == "cortex-a7"
    and .features == "+v7,+vfp4,+neon,+thumb2"
' "$work/target.json" >/dev/null
printf '%s\\n' 'ARMV7_TARGET_SPEC_RUSTUP_TOOLCHAIN_TEST_PASS'
