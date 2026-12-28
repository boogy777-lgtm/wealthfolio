#!/usr/bin/env bash
# WF-01, Linux host with Bash, coreutils, awk and adb. Use an isolated test device.
# Run "bash wf01-measure.sh PATH.apk device" or replace device with emulator.
# Only the operator judges the first successful Dashboard -> Insights transition.
# The reported elapsed time includes adb latency and operator reaction time.
set -euo pipefail
export LC_ALL=C
umask 077
pkg=com.teymz.wealthfolio
fail() { printf 'WF-01 incomplete. %s\n' "$*" >&2; exit 1; }
[[ $# == 2 && -f $1 && ( $2 == device || $2 == emulator ) ]] ||
  fail 'Usage: bash wf01-measure.sh PATH.apk device|emulator'
[[ -t 0 && -r /proc/uptime ]] || fail 'Use an interactive Linux terminal.'
for cmd in adb timeout sha256sum awk sort sed mktemp tee sleep; do
  command -v "$cmd" >/dev/null || fail "Missing $cmd"
done
# /proc/uptime is a monotonic clock with 10 ms resolution.
millis() { local t; read -r t _ </proc/uptime; echo "$((10#${t/./} * 10))"; }
bridge() { timeout 12 adb "$@" 2>/dev/null; }
remote() { bridge shell -T "$@"; }
serial=$(bridge get-serialno) || fail 'Select one authorized device with ANDROID_SERIAL.'
[[ -n $serial && $serial != unknown ]] || fail 'No authorized device.'
export ANDROID_SERIAL="$serial"
profile=$(remote am get-current-user)
[[ $profile =~ ^[0-9]+$ ]] || fail 'Unknown Android user.'
digest=$(sha256sum <"$1" | awk '{print $1}')
abi=$(remote getprop ro.product.cpu.abi)
model=$(remote getprop ro.product.model)
os=$(remote getprop ro.build.version.release)
page=$(remote getconf PAGE_SIZE)
[[ $abi == arm64-v8a && -n $model && -n $os && $page =~ ^[1-9][0-9]*$ ]] ||
  fail 'Need ARM64 and complete device metadata.'
# No airplane toggles or network requests. Abort on routed IPv4 or IPv6.
no_route='routes=$(ip -4 route show table all && ip -6 route show table all) || exit 1
[ -n "$routes" ] || exit 1
echo "$routes" | grep -Eq "^(default|0\.0\.0\.0/0|::/0) "
[ "$?" = 1 ] || exit 1'
preflight() {
  local maps path sum
  maps=$(bridge reverse --list) || fail 'Cannot verify adb reverse mappings.'
  [[ -z $maps ]] || fail 'Remove adb reverse mappings before the run.'
  [[ $(remote am get-current-user) == "$profile" ]] || fail 'Android user changed.'
  [[ $(remote settings get global airplane_mode_on) == 1 ]] || fail 'Enable airplane mode.'
  remote "$no_route" || fail 'A default route exists or route status is unavailable.'
  path=$(remote pm path --user "$profile" "$pkg")
  [[ $path =~ ^package:/data/app/[a-zA-Z0-9_~./+=-]+/base\.apk$ ]] ||
    fail 'Expected a single installed test APK.'
  sum=$(remote "toybox sha256sum '${path#package:}'") || fail 'Cannot hash installed APK.'
  [[ ${sum%% *} == "$digest" ]] || fail 'Installed APK differs from input.'
}
sample() {
  local n target delay actual row pid pss prev=''
  for ((n=1; n<=60; n++)); do
    target=$((start + n * 1000))
    delay=$((target - $(millis)))
    (( delay > 0 )) || fail "Missed PSS deadline at $n s."
    sleep "$(printf '%d.%03d' "$((delay / 1000))" "$((delay % 1000))")"
    actual=$(millis)
    (( actual - target < 250 )) || fail "Late PSS sample at $n s."
    row=$(remote "$no_route
p=\$(pidof $pkg) || exit 1
echo \"\$p\"
dumpsys meminfo -s \"\$p\"" | awk '
      NR==1 && NF==1 && $1~/^[0-9]+$/ {pid=$1}
      $1=="TOTAL" && $2=="PSS:" {pss=$3}
      $1=="TOTAL:" || ($1=="TOTAL" && $2~/^[0-9]+$/) {pss=$2}
      END {if(!pid || pss!~/^[1-9][0-9]*$/) exit 1; print pid,pss}') ||
      fail "Process, network or PSS check failed at $n s."
    read -r pid pss <<<"$row"
    [[ -z $prev || $prev == "$pid" ]] || fail 'Process restarted.'
    prev=$pid
    printf '%d\t%d\t%d\t%d\n' "$run" "$n" "$((actual-start))" "$pss"
  done
}
preflight
printf 'Model %s, Android %s, %s, page %s bytes, SHA-256 %s\n' "$model" "$os" "$abi" "$page" "$digest"
echo 'Use only a test profile with synthetic data. Stop Vite and disable all networking.'
echo 'Confirm that the test portfolio and currency survived a manual offline restart.'
read -rp 'Type TEST to allow five force-stops on this test profile: ' answer
[[ $answer == TEST ]] || fail 'Cancelled.'
out=$(mktemp -d ./wf01-XXXXXXXX)
printf 'Output under %s. Only summary.txt marks a complete series.\n' "$out"
printf 'kind=%s\nmodel=%s\nandroid=%s\nabi=%s\npage_bytes=%s\napk_sha256=%s\n' \
  "$2" "$model" "$os" "$abi" "$page" "$digest" >"$out/device.txt"
printf 'run\ttarget_s\trequest_ms\tpss_KiB\n' >"$out/pss.tsv"
printf 'run\tmanual_transition_ms\tpeak_pss_KiB\n' >"$out/runs.tsv"
trap 'if [[ -n ${worker:-} ]]; then kill "$worker" 2>/dev/null || true; fi' EXIT
for run in {1..5}; do
  read -rp "Run $run/5. Return to Dashboard, keep screen awake. Enter when ready. " answer
  preflight
  remote am force-stop --user "$profile" "$pkg" >/dev/null
  remote "if pidof $pkg >/dev/null; then exit 1; fi" || fail 'Process still running.'
  echo 'Tap Insights as soon as possible. Press Enter only once the destination opens.'
  start=$(millis)
  sample >>"$out/pss.tsv" & worker=$!
  launch=$(remote am start --user "$profile" -n "$pkg/.MainActivity") || fail 'Launch failed.'
  [[ $launch == *Starting:* && $launch != *Error* && $launch != *Warning* ]] ||
    fail 'Unexpected launch result.'
  read -rt 60 answer || fail 'No transition confirmed.'
  elapsed=$(($(millis) - start))
  [[ -z $answer && $elapsed -gt 0 && $elapsed -le 60000 ]] || fail 'Invalid confirmation.'
  echo 'Stay on this page until the next prompt.'
  wait "$worker" || fail 'PSS series incomplete.'
  worker=''
  preflight
  peak=$(awk -v r="$run" '$1==r {n++; if($4>m)m=$4} END {if(n!=60)exit 1; print m}' "$out/pss.tsv")
  printf '%d\t%d\t%d\n' "$run" "$elapsed" "$peak" >>"$out/runs.tsv"
done
median=$(sed 1d "$out/runs.tsv" | sort -k2,2n | awk 'NR==3 {print $2}')
peak=$(awk 'NR>1 && $3>m {m=$3} END {print m}' "$out/runs.tsv")
printf 'manual_transition_median_ms=%s\npeak_pss_KiB=%s\n' "$median" "$peak" | tee "$out/summary.txt"
