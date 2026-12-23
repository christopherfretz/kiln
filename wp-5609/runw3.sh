cd $B/wp-5609-probes
B="B0=$B/bin/b0-4bfd999da/kiln++ B1=$B/bin/b1-49cf57d12/kiln++ B2=$B/bin/main-15068a2d8/kiln++"
while [ "$(wc -l < data/w4.jsonl)" -lt 240 ]; do sleep 10; done
python3 measure.py pchbuild data/pch.jsonl 3 5 $B; python3 measure.py pchuse data/pch.jsonl 3 8 $B; python3 rss.py pchbuild+pchuse data/rss-pch.jsonl 6 3 $B
python3 measure.py w3 data/w3.jsonl 3 8 $B; python3 rss.py w3 data/rss-w3.jsonl 6 3 $B; echo ALLDONE
