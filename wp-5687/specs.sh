cd $B/wp-5687-probes
while IFS=$'\t' read -r n a; do
  KILN_PROTO=opt KILN_PROTO_ORDER=oo KILN_PROTO_OUT=o KILN_PROTO_SPECS=$B/wp-5687-probes/os.$n bin3/kiln++ $a </dev/null 2>/dev/null
  f=os.$n
  echo "$n rc=$? rows=$(wc -l < $f) completed=$(grep -c 'completed=Some' $f) implicit-completed=$(grep 'completed=Some' $f | grep -c ' Implicit') implicit-completed-no-poi=$(grep 'completed=Some' $f | grep ' Implicit' | grep -c 'poi=(0, 0)') kinds: $(cut -d' ' -f2 $f | sort | uniq -c | tr -s ' \n' ' ')"
done < cost.list
