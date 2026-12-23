cd $B/wp-5613-probes
until grep -q '^rc=' rel.log; do sleep 3; done; grep -q '^rc=0' rel.log || exit 1
mkdir -p rbin; cp $B/target-wp-5613/release/kiln rbin/kiln; cp $B/target-wp-5613/release/kiln++ rbin/kiln++
K=$B/wp-5613-probes/rbin/kiln++
( bash chg.sh $K new ) &
for s in nb nb2 nb3 nb4 nb5; do bash $s.sh $K fin-$s; done > fin.log 2>&1
for s in nb:base nb2:base2 nb3:base3 nb4:base4 nb5:base5; do a=${s%:*}; b=${s#*:}; echo "## $a off-exit differences"; diff <(grep ' off ' $b.txt | cut -d' ' -f1-4) <(grep ' off ' fin-$a.txt | cut -d' ' -f1-4) && echo none
 echo "## $a failed checks/crashes now"; grep -E 'internal|overflow|panick|rc=1[0-9][0-9]' fin-$a.txt | cut -c1-160
 echo "## $a records on differs from off now"; awk '{k=$1" "$2; if($3=="off")o[k]=$4; else r[k" "$3]=$4} END{for(i in r){split(i,p," "); if(o[p[1]" "p[2]]!=r[i])print i,r[i],"off",o[p[1]" "p[2]]}}' fin-$a.txt; done > fin.sum
wait
f=$B/worktrees/wp-5613/tests/conformance/class.member.lookup/using-virtual-lattice-depth20.cpp; std=$(grep -m1 -oE '^//@ std: *\S+' $f | awk '{print $3}')
for lv in 22 19; do for a in x86_64 aarch64; do for k in $B/bin/main-15068a2d8/kiln++ $K; do echo "$lv $a $(/usr/bin/time -f %es $k --target=$a-unknown-linux-gnu -std=${std:-c++20} -fclang-compat=$lv -S -emit-llvm -o - $f 2>&1 | grep -v '^[0-9.]*s$' | md5sum)"; done; done; done > lattice.txt
echo DONE >> lattice.txt
