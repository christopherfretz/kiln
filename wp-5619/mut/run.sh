cd $B/worktrees/wp-5619/crates/kiln_driver
one() { MUT=$1 timeout 300 $2 --test-threads 4 2>&1 | grep -E "FAILED|test result|panicked" | grep -v "result: FAILED\|^test result" | sed "s/^/$1 /" ; MUT=$1 timeout 300 $2 2>&1 | grep "test result" | sed "s/^/$1 /"; }
B=$B/wp-5619-probes/mut
for m in none M64 M68 M69 M61 M9 M34 M35 M36 M31 ODR M52; do one $m $B/eh; done
for m in none F1 F4pend F4rec F4pat M41 M39 M40 M89 M90 M91; do one $m $B/rv; done
