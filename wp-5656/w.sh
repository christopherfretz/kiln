P=$B/wp-5656-probes; cd $P; n=$(cat gates.sum conf.sum | wc -l); e=${1:-1}
for i in $(seq 32); do [ $(cat gates.sum conf.sum | wc -l) -ge $((n+e)) ] && break; sleep 5; done
tail -n +7 gates.sum; tail -n +5 conf.sum; grep -v "driver.crash" diff22.txt | tail -n +62; date +%T
