cd $B/wp-5609-probes
while [ "$(tail -1 logs/x.log)" != DONE ]; do sleep 10; done
B="B0=$B/bin/b0-4bfd999da/kiln++ B1=$B/bin/b1-49cf57d12/kiln++ B2=$B/bin/main-15068a2d8/kiln++"
python3 measure.py refl161+refl161@19 data/hdr.jsonl 3 8 $B; python3 rss.py refl161 data/rss-hdr.jsonl 6 3 $B
KILN_LLVM_DIR=$B/llvm22cxx19 python3 measure.py cxx19 data/hdr.jsonl 3 8 $B; KILN_LLVM_DIR=$B/llvm22cxx19 python3 rss.py cxx19 data/rss-hdr.jsonl 6 3 $B
for k in 1 1407; do KILN_X=$k python3 measure.py refl161+w4 data/x.jsonl 1 8 X$k=$B/bin/x1-toggles/kiln++; done
python3 measure.py refl161+w4 data/x.jsonl 1 8 XC=$B/bin/x1-toggles/kiln++
echo DONE
