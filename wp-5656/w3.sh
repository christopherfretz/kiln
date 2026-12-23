P=$B/wp-5656-probes; cd $P; s() { cat gates2.sum; grep "^rc=" rel2-build.log; ls diff.done 2>/dev/null; }; n=$(s | wc -l)
for i in $(seq 33); do [ $(s | wc -l) -gt $n ] && break; sleep 5; done
s; tail -1 rel2-build.log; tail -1 g-lints2.log; tail -1 diff-full22.txt; cut -d' ' -f1 /proc/loadavg; date +%T
