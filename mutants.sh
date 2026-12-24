#!/bin/bash
# mutants.sh NAMES-FILE TEST-COMMAND...: one build for all mutants. In a THROWAWAY worktree put a switch into the code:
#     pub fn mutant(m: &str) -> bool { std::env::var("KILN_MUT").is_ok_and(|v| v == m) }
# and at each condition of your change `if mutant("M3") { <changed> } else { <original> }`; build the test program once; then
#     mutants.sh names.txt ./test-program-abc123 my_module::     (or a script that runs conformance tests with that kiln++)
# First the command must pass with no mutant. A mutant is CAUGHT if the command then fails. A survivor needs a new test, or a sentence why no
# program can see it. Never commit the switch.
set -u
names=$1; shift; surv=0
KILN_MUT= "$@" >/dev/null 2>&1 || { echo "the command fails WITHOUT a mutant: no result" >&2; exit 2; }
while read -r m _; do
  [ -n "$m" ] || continue
  o=$(KILN_MUT=$m timeout "${LIMIT:-900}" "$@" 2>&1 </dev/null); rc=$?
  if [ $rc = 0 ]; then echo "$m SURVIVED"; surv=$((surv + 1)); else echo "$m caught (exit $rc) $(echo "$o" | grep -cE '^test .* FAILED|^ *FAIL ') tests"; fi
done < "$names"
echo "$surv survived"; [ $surv = 0 ]
