P=$B/wp-5656-probes; cd $P; s() { cat gates.sum; ls diff.done 2>/dev/null; }; n=$(s | wc -l)
for i in $(seq 33); do [ $(s | wc -l) -gt $n ] && break; sleep 5; done
tail -n +8 gates.sum; ls diff.done 2>/dev/null; grep MISSING diff-full22.txt; wc -l < diff-full22.txt; tail -1 diff-full22.txt; date +%T
