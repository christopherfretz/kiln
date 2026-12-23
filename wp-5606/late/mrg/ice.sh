# ice.sh <compiler> [flags]: coordinator's ice_a / ice_s, importer, text and header, -O0 and -O2
D=$T/claude-0/-Volumes-AgentWork-the lead/5a6feb04-9307-4a35-bf97-e1137b6f418a/scratchpad/m5606; W=$B/wp-5606-probes/late/mrg/ice; mkdir -p $W; cd $W; C="$* -std=c++20 -w"
grep -v 'printf\|^int main' $D/t.cpp > p.hpp; grep 'printf' $D/t.cpp > pu.cpp; cp $D/m.cppm $D/u.cpp $D/t.cpp .
for o in -O0 -O2; do
$C $o --precompile m.cppm -o m.pcm && $C $o -c m.cppm -o m.o && $C $o -fmodule-file=m=m.pcm u.cpp m.o -o a.x && echo "$* $o importer: $(./a.x)"
$C $o t.cpp -o a.x && echo "$* $o text:     $(./a.x)"
$C $o -x c++-header p.hpp -o p.pch && $C $o -include-pch p.pch pu.cpp -o a.x && echo "$* $o pch:      $(./a.x)"
done
