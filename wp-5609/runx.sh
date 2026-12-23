cd $B/wp-5609-probes
X=$B/bin/x1-toggles/kiln++
python3 measure.py w1+w2 data/x.jsonl 1 10 XC=$X
for k in 1 128 2 4 8 16 32 64 256 1024; do KILN_X=$k python3 measure.py w1+w2 data/x.jsonl 1 10 X$k=$X; done
for k in 1023 1407; do KILN_X=$k python3 measure.py w1+w2 data/x.jsonl 1 10 X$k=$X; done
KILN_XC=friend_spec_locs,friend_bindings,shadow_using,using_shadows,unresolved_found,decl_qualifier,trait_rhs_loc python3 measure.py w1+w2 data/x.jsonl 1 10 XCold=$X
echo DONE
