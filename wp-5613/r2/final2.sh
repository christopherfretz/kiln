# final2.sh: the whole corpus dump diff
cd $B/wp-5613-probes/r2; echo $$ > final2.pid; ulimit -c 0
J=8 python3 dumpdiff.py $B/bin/main-15068a2d8/kiln++ $PWD/final/kiln++ $PWD/ddFinal $(cat order.txt)
