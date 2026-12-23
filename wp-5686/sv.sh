ulimit -v 8388608; cd $B/wp-5686-probes
for v in 22 19; do mkdir -p pl/$v; (cd pl/$v; nice -n 15 python3 $B/wp-5645-probes/places/gen.py $B/wp-5686-probes/k/kiln++ $v > ../new$v.txt 2>&1) & done
(cd mv; nice -n 15 python3 ../mv.py > ../mv.txt 2>&1) &
wait; echo surveys done
