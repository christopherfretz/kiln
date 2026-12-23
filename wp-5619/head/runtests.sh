#!/bin/bash
# runtests.sh <build log> : runs the test binaries that build made, two at a time, from their package directory
P=$B/wp-5619-probes; W=$B/worktrees/wp-5619; L=$P/gates-final.log
source $LEAD/scripts/kiln-env.sh $W >/dev/null 2>&1
one() { # "<source> <binary>"
  set -- $1; src=$1; bin=$2; pk=$(basename $bin | sed 's/-[0-9a-f]\{16\}$//')
  c=$(grep -l "" $W/crates/*/tests/$pk.rs 2>/dev/null | head -1); if [ $src = src/lib.rs ] || [ $src = src/main.rs ] || [ ${src#src} != $src ]; then d=$W/crates/$pk; else d=$(dirname $(dirname $c)); fi
  [ -n "$CR" ] && d=$W/crates/$CR
  [ -d "$d" ] || d=$W/crates/kiln_driver; cd $d; o=$P/t-$(basename $d)-$pk.log
  CARGO_MANIFEST_DIR=$d nice $bin > $o 2>&1; r=$?
  echo "$(date +%T) $(basename $d)/$pk rc=$r $(grep '^test result' $o | sed 's/; 0 measured.*//')" >> $L; }
export -f one; export P W L CR
grep -o 'Executable .*' $1 | sed 's/Executable \(unittests \)\?//; s/[()]//g' | xargs -P ${J:-2} -I{} bash -c 'one "{}"'
echo "$(date +%T) runtests $1 done" >> $L
