P=$B/wp-5656-probes; cd $P/f1
for s in 20 17; do nice -n 15 python3 f2.py $s c22=clang++-22 c19=clang++-19 k22=$P/bin-rel2/kiln++ k19=$P/bin-rel2/kiln++,-fclang-compat=19 base=$B/bin/wp5599-c3-release/kiln++ main=$B/bin/main-301d44dbb/kiln++ > f2-$s.txt 2> f2-$s.err; done; touch go2.done
