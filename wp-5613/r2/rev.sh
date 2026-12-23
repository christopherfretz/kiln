# rev.sh <release kiln++>: each reverted clause (KREV letter) over the round's conformance tests at both oracles, and the driver and unit tests.
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5613; cd $B/worktrees/wp-5613; K=$1; R=$B/wp-5613-probes/r2; mkdir -p $R/rev; ulimit -c 0
D=tests/conformance/written_refs; NEW=$(printf "$D/%s.cpp " partial-arg-closure-key-name partial-arg-offsetof partial-arg-reflect-name partial-arg-requires-unrowed-name deduction-requires-unrowed-name reflect-name-counts-once completed-unrowed-name failed-deduction-shared-key)
DT=$(ls -t $B/target-wp-5613/debug/deps/written_refs_partial_args-* | grep -v '\.d$' | head -1); ST=$(ls -t $B/target-wp-5613/debug/deps/kiln_sema-* | grep -v '\.\(d\|rlib\|rmeta\)$' | head -1)
for l in 0 a b A B p P q 1 r s 3 4 c d e g h u; do
 KREV=n$l $B/wp-5613-probes/bin/xtask test --compiler $K --no-oracle $NEW > $R/rev/$l.conf 2>&1; c=$?
 d=-; [ -n "$2" ] && { KREV=n$l $DT > $R/rev/$l.drv 2>&1; d=$?; }
 u=-; [ -n "$3" ] && { KREV=n$l $ST written_keys > $R/rev/$l.unit 2>&1; u=$?; }
 echo "$l conf=$c [$(grep -aoE 'FAIL[A-Z]* +[^ ]*' $R/rev/$l.conf | sed 's/.*written_refs.//' | sort -u | tr '\n' ' ')] driver=$d [$(grep -a '^test .*FAILED' $R/rev/$l.drv 2>/dev/null | awk '{print $2}' | tr '\n' ' ')] unit=$u [$(grep -a '^test .*FAILED' $R/rev/$l.unit 2>/dev/null | awk '{print $2}' | sed 's/.*:://' | tr '\n' ' ')]"
done
