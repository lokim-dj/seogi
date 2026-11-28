#!/usr/bin/env bash
# Checks release installers with VirusTotal (API v3) and prints one Markdown
# line per file for the release text: how many antivirus engines flagged it,
# which ones, and the address of the full report.
#
#   VIRUSTOTAL_API_KEY=… scripts/ci/virustotal-scan.sh FILE…
#
# A file whose SHA-256 VirusTotal already knows is not uploaded again; its
# last report is used. Otherwise the file is uploaded and its analysis waited
# for. The free public key allows 4 requests a minute, so requests are spaced
# VT_GAP seconds apart (default 16), and everything gives up after
# VT_DEADLINE seconds (default 900). Over the quota (HTTP 429) it waits
# VT_QUOTA_WAIT seconds (default 60) and asks again.
#
# This must never stop a release. It always exits 0: when the key is missing
# or VirusTotal fails or is too slow, the line for that file says the check
# could not be done automatically, and the reason goes to stderr (the job
# log). Only stdout goes into the release text.
#
# The key is read from the environment only. It is written to a header file
# readable by this user alone and handed to curl with -H @file, so it appears
# neither in a command line nor in the log. Do not add `set -x` here.
#
# VT_API (default https://www.virustotal.com/api/v3) is overridable for the
# tests in scripts/ci/virustotal-scan.test.sh, which use saved sample replies.

set -uo pipefail

api="${VT_API:-https://www.virustotal.com/api/v3}"
gui="https://www.virustotal.com/gui/file"
gap="${VT_GAP:-16}"
deadline_s="${VT_DEADLINE:-900}"
quota_wait="${VT_QUOTA_WAIT:-60}"
manual="자동으로 하지 못함, 손으로 확인 필요"

log() { echo "virustotal: $*" >&2; }

# One line when nothing could be checked at all.
give_up() {
  log "$1"
  echo "- 백신 검사: ${manual}"
  exit 0
}

[ "$#" -gt 0 ] || give_up "no files given"
command -v jq > /dev/null || give_up "jq is not installed"
command -v curl > /dev/null || give_up "curl is not installed"

# Whitespace and line ends around a pasted key would break the header.
key="${VIRUSTOTAL_API_KEY:-}"
key="${key//[$'\r\n\t ']/}"
[ -n "$key" ] || give_up "VIRUSTOTAL_API_KEY is not set (repository secret missing?)"

work="$(mktemp -d)" || give_up "cannot make a temporary folder"
trap 'rm -rf "$work"' EXIT
(
  umask 077
  printf 'x-apikey: %s\n' "$key" > "$work/header"
) || give_up "cannot write the request header"
unset key VIRUSTOTAL_API_KEY

start="$(date +%s)"
last_request=0

left() { echo $((start + deadline_s - $(date +%s))); }

# vt OUT URL [curl args…] — one request, spaced from the last by $gap
# seconds and cut off at the deadline; over the quota (429) it waits a minute
# and asks again while there is time. Sets `code` to the HTTP status ("000"
# when there was no answer); the reply body is in OUT. Call it directly, not
# in $(…): a subshell would lose `last_request` and with it the spacing.
vt() {
  local out="$1" url="$2" wait now budget
  shift 2
  while :; do
    now="$(date +%s)"
    wait=$((last_request + gap - now))
    if [ "$wait" -gt 0 ]; then sleep "$wait"; fi
    budget="$(left)"
    if [ "$budget" -le 0 ]; then
      code="000"
      return
    fi
    rm -f "$out"
    last_request="$(date +%s)"
    code="$(curl -sS --max-time "$budget" -o "$out" -w '%{http_code}' \
      -H @"$work/header" "$@" "$url" 2> "$work/curl.err")" || true
    if [ -s "$work/curl.err" ]; then log "curl: $(head -c 300 "$work/curl.err")"; fi
    code="${code:-000}"
    if [ "$code" = "429" ] && [ "$(left)" -gt "$quota_wait" ]; then
      log "over the request quota, waiting ${quota_wait} s"
      last_request=$(($(date +%s) + quota_wait - gap))
      continue
    fi
    return
  done
}

# Why a reply was not a success, for the log: VirusTotal's error code and
# message (never the request, so never the key).
why() {
  local code="$1" out="$2" detail=""
  detail="$(jq -r '.error | "\(.code // ""): \(.message // "")"' "$out" 2> /dev/null | head -c 300)"
  echo "HTTP ${code}${detail:+ ($detail)}"
}

# Stats and engine results → "total<TAB>flagged<TAB>engine: label, …".
# total counts the engines that gave a verdict (not timeouts, failures or
# unsupported file types), flagged those that called it malicious or
# suspicious. Engine names and labels are VirusTotal's text, so characters
# that would change the Markdown are dropped.
summarize() {
  jq -r '
    def clean: tostring | gsub("[^A-Za-z0-9 ._:/+()!#-]"; "") | .[0:60];
    (.stats // {}) as $s
    | (($s.malicious // 0) + ($s.suspicious // 0) + ($s.undetected // 0) + ($s.harmless // 0)) as $total
    | (($s.malicious // 0) + ($s.suspicious // 0)) as $flagged
    | [ (.results // {}) | to_entries[]
        | select(.value.category == "malicious" or .value.category == "suspicious")
        | "\((.value.engine_name // .key) | clean): \((.value.result // .value.category) | clean)" ]
      | sort | join(", ") as $names
    | "\($total)\t\($flagged)\t\($names)"'
}

files=("$@")
n="${#files[@]}"
declare -a sha name state analysis result

# 1. Each file: its SHA-256, VirusTotal's report if it has one, otherwise an
#    upload.
for i in "${!files[@]}"; do
  f="${files[$i]}"
  name[i]="$(basename "$f")"
  state[i]="failed"
  if [ ! -f "$f" ]; then
    log "${name[i]}: no such file"
    continue
  fi
  sha[i]="$(sha256sum "$f" | cut -d' ' -f1)"
  out="$work/file-$i.json"
  vt "$out" "$api/files/${sha[i]}"
  if [ "$code" = "200" ]; then
    jq '.data.attributes | {stats: .last_analysis_stats, results: .last_analysis_results}' \
      "$out" > "$work/result-$i.json" 2> /dev/null || true
    if [ -s "$work/result-$i.json" ] && [ "$(summarize < "$work/result-$i.json" | cut -f1)" -gt 0 ] 2> /dev/null; then
      log "${name[i]}: already known to VirusTotal, using its last report"
      state[i]="done"
      continue
    fi
    log "${name[i]}: known but without a finished report, uploading"
  elif [ "$code" = "404" ]; then
    log "${name[i]}: not known to VirusTotal yet, uploading"
  else
    log "${name[i]}: looking it up failed: $(why "$code" "$out")"
    continue
  fi

  # Files over 32 MB need an upload address of their own (up to 650 MB).
  target="$api/files"
  size="$(stat -c %s "$f" 2> /dev/null || stat -f %z "$f")"
  if [ "$size" -gt $((32 * 1024 * 1024)) ]; then
    vt "$out" "$api/files/upload_url"
    target="$(jq -r '.data // empty' "$out" 2> /dev/null)"
    # The address must use the API's own scheme (https, except in the tests).
    if [ "$code" != "200" ] || [[ "$target" != "${api%%://*}://"* ]]; then
      log "${name[i]}: no upload address: $(why "$code" "$out")"
      continue
    fi
  fi
  vt "$out" "$target" -X POST -F "file=@$f"
  analysis[i]="$(jq -r '.data.id // empty' "$out" 2> /dev/null)"
  if [ "$code" != "200" ] || [ -z "${analysis[i]}" ]; then
    log "${name[i]}: upload failed: $(why "$code" "$out")"
    continue
  fi
  log "${name[i]}: uploaded, waiting for the analysis"
  state[i]="waiting"
done

# 2. Wait for the uploads' analyses, asking about each in turn.
while :; do
  waiting=0
  for i in "${!files[@]}"; do
    [ "${state[i]}" = "waiting" ] || continue
    if [ "$(left)" -le 0 ]; then break 2; fi
    out="$work/analysis-$i.json"
    vt "$out" "$api/analyses/${analysis[i]}"
    if [ "$code" = "200" ]; then
      status="$(jq -r '.data.attributes.status // empty' "$out" 2> /dev/null)"
      if [ "$status" = "completed" ]; then
        jq '.data.attributes | {stats, results}' "$out" > "$work/result-$i.json" 2> /dev/null || true
        state[i]="done"
        log "${name[i]}: analysis finished"
        continue
      fi
      log "${name[i]}: analysis ${status:-in an unknown state}"
    elif [ "$code" = "000" ]; then
      log "${name[i]}: no answer yet: $(why "$code" "$out")"
    else
      log "${name[i]}: asking about the analysis failed: $(why "$code" "$out")"
      state[i]="failed"
      continue
    fi
    waiting=$((waiting + 1))
  done
  [ "$waiting" -gt 0 ] || break
done

# 3. One line per file.
for i in "${!files[@]}"; do
  label="- 백신 검사(VirusTotal) \`${name[i]}\`"
  if [ "${state[i]}" = "waiting" ]; then
    log "${name[i]}: gave up waiting after ${deadline_s} s"
    state[i]="failed"
  fi
  line=""
  if [ "${state[i]}" = "done" ]; then
    line="$(summarize < "$work/result-$i.json" 2> /dev/null)"
  fi
  IFS=$'\t' read -r total flagged names <<< "$line"
  if [[ "${total:-}" =~ ^[0-9]+$ ]] && [ "$total" -gt 0 ] && [[ "${flagged:-}" =~ ^[0-9]+$ ]]; then
    detail=""
    if [ -n "${names:-}" ]; then detail=" (${names})"; fi
    echo "${label}: ${total}곳 중 ${flagged}곳 탐지${detail} — ${gui}/${sha[i]}"
  else
    if [ "${state[i]}" = "done" ]; then log "${name[i]}: the report had no verdicts"; fi
    if [ -n "${sha[i]:-}" ]; then
      echo "${label}: ${manual} — ${gui}/${sha[i]}"
    else
      echo "${label}: ${manual}"
    fi
  fi
done
log "done in $(($(date +%s) - start)) s for ${n} file(s)"
exit 0
