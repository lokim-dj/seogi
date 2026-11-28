#!/usr/bin/env bash
# Tests for virustotal-scan.sh against a stand-in API (virustotal-fake.py)
# that answers with saved sample replies. No network, no real key.
#
#   bash scripts/ci/virustotal-scan.test.sh

set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
scan="$here/virustotal-scan.sh"
tmp="$(mktemp -d)"
server=""
trap '[ -n "$server" ] && kill "$server" 2> /dev/null; rm -rf "$tmp"' EXIT
failures=0
key="test-key-$RANDOM$RANDOM"

printf 'mac' > "$tmp/Seogi_1.0.0_aarch64.dmg"
printf 'windows' > "$tmp/Seogi_1.0.0_x64-setup.exe"
truncate -s 33M "$tmp/Seogi_1.0.0_big-setup.exe"
mac_sha="$(sha256sum "$tmp/Seogi_1.0.0_aarch64.dmg" | cut -d' ' -f1)"
win_sha="$(sha256sum "$tmp/Seogi_1.0.0_x64-setup.exe" | cut -d' ' -f1)"
gui="https://www.virustotal.com/gui/file"

start_fake() {
  : > "$tmp/log"
  rm -f "$tmp/port"
  env "$@" FAKE_KEY="$key" FAKE_LOG="$tmp/log" python3 -I "$here/virustotal-fake.py" "$tmp/port" &
  server=$!
  for _ in $(seq 50); do [ -s "$tmp/port" ] && break; sleep 0.1; done
  api="http://127.0.0.1:$(cat "$tmp/port")/api/v3"
}

stop_fake() {
  kill "$server" 2> /dev/null
  wait "$server" 2> /dev/null
  server=""
}

# run NAME [VAR=value…] -- FILE… : runs the scan, keeps stdout, stderr and
# the exit status.
run() {
  local name="$1"
  shift
  local vars=()
  while [ "$1" != "--" ]; do vars+=("$1"); shift; done
  shift
  env VT_API="$api" VT_GAP=0 VT_DEADLINE=20 VIRUSTOTAL_API_KEY="$key" "${vars[@]}" \
    bash "$scan" "$@" > "$tmp/out" 2> "$tmp/err"
  status=$?
  echo "## $name"
}

expect() {
  if [ "$status" -ne 0 ]; then echo "FAIL: exit status $status"; failures=$((failures + 1)); fi
  if ! diff <(printf '%s\n' "$@") "$tmp/out"; then
    echo "FAIL: output differs (stderr follows)"
    cat "$tmp/err"
    failures=$((failures + 1))
  fi
  if grep -qF "$key" "$tmp/out" "$tmp/err"; then
    echo "FAIL: the key was printed"
    failures=$((failures + 1))
  fi
  if grep -q 'key=bad' "$tmp/log" 2> /dev/null; then
    echo "FAIL: a request went without the key"
    failures=$((failures + 1))
  fi
}

expect_log() {
  if ! grep -q "$1" "$tmp/log"; then echo "FAIL: no request matching '$1'"; cat "$tmp/log"; failures=$((failures + 1)); fi
}

expect_no_log() {
  if grep -q "$1" "$tmp/log"; then echo "FAIL: unexpected request '$1'"; cat "$tmp/log"; failures=$((failures + 1)); fi
}

api="http://127.0.0.1:9/api/v3"
: > "$tmp/log"

run "no key: one line, nothing asked" VIRUSTOTAL_API_KEY= -- "$tmp/Seogi_1.0.0_aarch64.dmg" "$tmp/Seogi_1.0.0_x64-setup.exe"
expect "- 백신 검사: 자동으로 하지 못함, 손으로 확인 필요"

run "a key of only whitespace counts as none" "VIRUSTOTAL_API_KEY=  " -- "$tmp/Seogi_1.0.0_aarch64.dmg"
expect "- 백신 검사: 자동으로 하지 못함, 손으로 확인 필요"

start_fake FAKE_KNOWN="$mac_sha"
run "known file reused, unknown uploaded and waited for" -- "$tmp/Seogi_1.0.0_aarch64.dmg" "$tmp/Seogi_1.0.0_x64-setup.exe"
expect \
  "- 백신 검사(VirusTotal) \`Seogi_1.0.0_aarch64.dmg\`: 62곳 중 0곳 탐지 — $gui/$mac_sha" \
  "- 백신 검사(VirusTotal) \`Seogi_1.0.0_x64-setup.exe\`: 70곳 중 2곳 탐지 (EngineY: Unsafe click(here)  label, EngineZ: Trojan:Win32/Sample.A!ml) — $gui/$win_sha"
expect_log "POST /api/v3/files key=ok"
expect_no_log "upload_url"
if [ "$(grep -c '^POST' "$tmp/log")" -ne 1 ]; then echo "FAIL: the known file was uploaded"; failures=$((failures + 1)); fi
stop_fake

start_fake FAKE_KNOWN="$mac_sha"
begin="$(date +%s)"
run "requests are spaced VT_GAP apart" VT_GAP=2 -- "$tmp/Seogi_1.0.0_aarch64.dmg" "$tmp/Seogi_1.0.0_x64-setup.exe"
took=$(($(date +%s) - begin))
requests="$(wc -l < "$tmp/log")"
# 2 lookups, 1 upload, 2 polls: 4 gaps of 2 s at least.
if [ "$requests" -ne 5 ] || [ "$took" -lt 8 ]; then
  echo "FAIL: $requests requests in $took s (want 5 in 8 s or more)"
  failures=$((failures + 1))
fi
stop_fake

start_fake FAKE_NEVER_DONE=1
run "an analysis that never ends is asked about only every VT_GAP" VT_GAP=2 VT_DEADLINE=7 -- "$tmp/Seogi_1.0.0_x64-setup.exe"
requests="$(wc -l < "$tmp/log")"
if [ "$requests" -gt 5 ]; then
  echo "FAIL: $requests requests in 7 s with 2 s apart"
  failures=$((failures + 1))
fi
stop_fake

start_fake FAKE_PENDING="$mac_sha"
run "known without a finished report is uploaded" -- "$tmp/Seogi_1.0.0_aarch64.dmg"
expect "- 백신 검사(VirusTotal) \`Seogi_1.0.0_aarch64.dmg\`: 70곳 중 2곳 탐지 (EngineY: Unsafe click(here)  label, EngineZ: Trojan:Win32/Sample.A!ml) — $gui/$mac_sha"
stop_fake

start_fake
run "over 32 MB goes through an upload address" -- "$tmp/Seogi_1.0.0_big-setup.exe"
big_sha="$(sha256sum "$tmp/Seogi_1.0.0_big-setup.exe" | cut -d' ' -f1)"
expect "- 백신 검사(VirusTotal) \`Seogi_1.0.0_big-setup.exe\`: 70곳 중 2곳 탐지 (EngineY: Unsafe click(here)  label, EngineZ: Trojan:Win32/Sample.A!ml) — $gui/$big_sha"
expect_log "GET /api/v3/files/upload_url key=ok"
expect_log "POST /api/v3/big-upload key=ok"
stop_fake

start_fake FAKE_QUOTA_FIRST=1 FAKE_KNOWN="$mac_sha"
run "over the quota: waits and asks again" VT_QUOTA_WAIT=1 -- "$tmp/Seogi_1.0.0_aarch64.dmg"
expect "- 백신 검사(VirusTotal) \`Seogi_1.0.0_aarch64.dmg\`: 62곳 중 0곳 탐지 — $gui/$mac_sha"
grep -q "over the request quota" "$tmp/err" || { echo "FAIL: the wait is not logged"; failures=$((failures + 1)); }
stop_fake

start_fake FAKE_LOOKUP_ERROR=1
run "API error: a line per file, still exit 0" -- "$tmp/Seogi_1.0.0_aarch64.dmg" "$tmp/Seogi_1.0.0_x64-setup.exe"
expect \
  "- 백신 검사(VirusTotal) \`Seogi_1.0.0_aarch64.dmg\`: 자동으로 하지 못함, 손으로 확인 필요 — $gui/$mac_sha" \
  "- 백신 검사(VirusTotal) \`Seogi_1.0.0_x64-setup.exe\`: 자동으로 하지 못함, 손으로 확인 필요 — $gui/$win_sha"
grep -q "HTTP 500 (TransientError" "$tmp/err" || { echo "FAIL: the reason is not logged"; failures=$((failures + 1)); }
stop_fake

start_fake FAKE_NEVER_DONE=1 FAKE_KNOWN="$mac_sha"
run "analysis never finishes: gives up at the deadline" VT_DEADLINE=3 VT_GAP=1 -- "$tmp/Seogi_1.0.0_aarch64.dmg" "$tmp/Seogi_1.0.0_x64-setup.exe"
expect \
  "- 백신 검사(VirusTotal) \`Seogi_1.0.0_aarch64.dmg\`: 62곳 중 0곳 탐지 — $gui/$mac_sha" \
  "- 백신 검사(VirusTotal) \`Seogi_1.0.0_x64-setup.exe\`: 자동으로 하지 못함, 손으로 확인 필요 — $gui/$win_sha"
grep -q "gave up waiting" "$tmp/err" || { echo "FAIL: the timeout is not logged"; failures=$((failures + 1)); }
stop_fake

api="http://127.0.0.1:9/api/v3"
: > "$tmp/log"
run "no answer at all" VT_DEADLINE=5 -- "$tmp/Seogi_1.0.0_aarch64.dmg"
expect "- 백신 검사(VirusTotal) \`Seogi_1.0.0_aarch64.dmg\`: 자동으로 하지 못함, 손으로 확인 필요 — $gui/$mac_sha"

run "a missing file" -- "$tmp/nothing.dmg"
expect "- 백신 검사(VirusTotal) \`nothing.dmg\`: 자동으로 하지 못함, 손으로 확인 필요"

if [ "$failures" -gt 0 ]; then
  echo "$failures failure(s)"
  exit 1
fi
echo "all passed"
