# final1.sh: the round's programs and generated sets on r2/final/kiln++ against main 15068a2d8, results in finalruns/
cd $B/wp-5613-probes/r2; echo $$ > final1.pid; M=$B/bin/main-15068a2d8/kiln++; H=$PWD/final/kiln++; mkdir -p finalruns; ulimit -c 0
for d in heads places arms matrix between; do J=8 python3 run_matrix.py $M $H $d > finalruns/$d.log 2>&1; echo "$d rc=$? $(tail -2 finalruns/$d.log | head -1)" >> finalruns/summary; done
for d in arms places matrix between; do python3 cls.py finalruns/$d.log $d > finalruns/$d.cls 2>&1; echo "$d against main: $(tail -n +1 finalruns/$d.cls | tr '\n' ';' | cut -c1-300)" >> finalruns/summary; done
python3 cmpn.py $H > finalruns/cmpn.log 2>&1; echo "cmpn rc=$? $(tail -1 finalruns/cmpn.log)" >> finalruns/summary
bash ../conf.sh; echo CONFDONE >> finalruns/summary
echo ALLDONE >> finalruns/summary
