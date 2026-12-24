#!/usr/bin/env bash
# usage: sweep-run.sh <command> [args...]
# Runs ONE command of a self-written sweep (a compiler over one file, one test program) in one of N shared slots, so that all
# sweeps of this container together keep at most N processes busy, however many workers each script has. Waits while all are taken.
# The slot is a file lock on a descriptor the command inherits: it is free again when the command ends, also when it is killed.
# N: /run/kiln-sweep/slots (read on every call), default 24. cargo and `xtask test` do NOT use this: a job server caps those.
# A package named in /run/kiln-sweep/prio ("<slots> wp-NNNN [wp-NNNN ...]", read on every try) has that many slots of its own BESIDE the N:
# lower `slots` by the same number. A call belongs to it if its command line or its directory has the name. No such file: no priority.
# Costs a few ms per call. With perf: sweep-run.sh perf stat ... kiln++ ... (outside), so that it is not measured.
# Replace this file only by mv of a new one: waiting calls still read the old one.
# A call without a memory limit gets one of 8 GiB address space.
# Only the soft limit: `xtask test` sets 9 GiB by itself and must be able to raise it. A program built with a sanitizer reserves far more: SWEEP_NO_LIMIT=1 for that call.
[ -n "${SWEEP_NO_LIMIT:-}" ] || [ "$(ulimit -v)" != unlimited ] || ulimit -S -v 8388608
_swr_D=/run/kiln-sweep
[ -d "$_swr_D" ] || mkdir -p "$_swr_D"
while :; do
  _swr_N=24; _swr_K=slot; [ -r "$_swr_D/slots" ] && read -r _swr_N <"$_swr_D/slots"
  if [ -r "$_swr_D/prio" ] && read -r _swr_P _swr_names <"$_swr_D/prio" && [ "${_swr_P:-0}" -gt 0 ] 2>/dev/null; then
    for _swr_n in $_swr_names; do [[ "$* $PWD/" =~ $_swr_n([^0-9]|$) ]] && { _swr_N=$_swr_P; _swr_K=prio-slot; break; }; done
  fi
  _swr_s=$((RANDOM % _swr_N))
  for ((_swr_i = 0; _swr_i < _swr_N; _swr_i++)); do
    exec 9>"$_swr_D/$_swr_K.$(((_swr_s + _swr_i) % _swr_N))"
    flock -n 9 && exec "$@"
  done
  flock -w 1 9 && exec "$@"
done
