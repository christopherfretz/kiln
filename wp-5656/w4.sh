P=$B/wp-5656-probes; cd $P; s() { cat gates3.sum conf2.sum 2>/dev/null; grep "^rc=" rel2-build.log; ls diff.done same.done 2>/dev/null; }; n=$(s | wc -l)
for i in $(seq 33); do [ $(s | wc -l) -gt $n ] && break; sleep 5; done
s; echo "diff: $(tail -1 diff-full22.txt)"; echo "same: $(wc -l < same-22.txt 2>/dev/null) $(wc -l < same-19.txt 2>/dev/null)"; cut -d' ' -f1 /proc/loadavg; date +%T
