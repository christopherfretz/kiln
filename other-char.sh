#!/bin/bash
# Standing gate (2026-12-23): the NEW and CHANGED tests of a head, with --target=aarch64-linux-gnu and with -funsigned-char,
# in the land run's four modes. Usage: other-char.sh <worktree> <kiln++> <xtask of that worktree> <log dir>
# The base is `git merge-base HEAD origin/main`. Prints one line per run, then the tests that fail in a variant and pass natively:
#   HOST = the log shows only a missing aarch64 header, linker, library or emulator of this host: not covered here, name it in the PR body;
#   LOOK = everything else: fix the test (or the code), or pin the target. Logs: <log dir>/<variant>-<mode 1..4>.log
# The runner sets its own memory limit: no ulimit here. Rust tests (cargo) with C++ in them are NOT covered: read yours for a plain `char` or a target.
# A test that needs one target pins it (//@ args: --target=...): a target the test gives itself wins here, since it comes later.
set -u
W=$(realpath "$1") K=$(realpath -s "$2") X=$(realpath -s "$3"); mkdir -p "$4"; L=$(realpath "$4")
cd "$W" || exit 2
# a changed file under Inputs/ brings in its whole directory's tests that name it
B=$(git merge-base HEAD origin/main)
git diff --name-only --diff-filter=AMR "$B" -- tests/conformance tests/codegen > "$L/files.txt"
: > "$L/tests.txt"
while read -r f; do
  case "$f" in
    */Inputs/*) d=${f%%/Inputs/*}; grep -lF -- "${f#"$d"/}" "$d"/*.cpp "$d"/*.cppm 2>/dev/null >> "$L/tests.txt" ;;
    *.cpp|*.cppm|*.c|*.ii|*.i) echo "$f" >> "$L/tests.txt" ;;
  esac
done < "$L/files.txt"
sort -u -o "$L/tests.txt" "$L/tests.txt"
n=$(wc -l < "$L/tests.txt"); echo "$n tests (new, changed, or using a changed input)"; [ "$n" = 0 ] && exit 0
mapfile -t T < "$L/tests.txt"
for v in host aarch64 uchar; do
  case $v in host) F=;; aarch64) F=--target=aarch64-linux-gnu;; uchar) F=-funsigned-char;; esac
  printf '#!/bin/bash\nexec %q %s "$@"\n' "$K" "$F" > "$L/kiln-$v.sh"; chmod +x "$L/kiln-$v.sh"
  i=0
  for m in "" "--bmi-kind 1" "--bmi-kind 2" "--bmi-kind 2 --bmi-image"; do
    i=$((i+1)); o="$L/$v-$i.log"
    ( timeout 1800 nice -n 15 "$X" test --jobs 4 --compiler "$L/kiln-$v.sh" $m "${T[@]}" ) > "$o" 2>&1
    rc=$?
    grep -q "no test files\|no tests" "$o" && { echo "$v [${m:-plain}] no module test among them"; continue; }
    echo "$v [${m:-plain}] rc=$rc $(grep -E 'passed|failed' "$o" | tail -1)"
  done
done

cat > "$L/cmp.py" <<'P'
import re,sys,os
L=sys.argv[1]; heads=re.compile(r'^(ERROR|FAIL|FAILED|XPASS|KILLED|TIMEOUT)\s+(\S+)')
def read(p):
    out={};cur=None
    for l in open(p,errors='replace'):
        m=heads.match(l)
        if m: cur=m[2]; out[cur]=''
        elif l.startswith('test result'): cur=None
        elif cur: out[cur]+=l
    return out
host=re.compile(r"file not found|cannot find (-l|crt)|unable to find|cannot execute|Exec format error|incompatible with elf|skipping incompatible|unrecogni[sz]ed emulation|unknown emulation|is incompatible with",re.I)
for i in '1234':
    base=read(f'{L}/host-{i}.log')
    for t in sorted(base): print(f'LOOK  native  mode {i}  {t}')
    for v in ('aarch64','uchar'):
        for t,x in sorted(read(f'{L}/{v}-{i}.log').items()):
            if t not in base: print(('HOST' if v=='aarch64' and host.search(x) else 'LOOK')+f'  {v}  mode {i}  {t}')
P
python3 -I "$L/cmp.py" "$L"
