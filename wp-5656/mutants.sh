P=$B/wp-5656-probes; cd $B/worktrees/wp-5656; export XT=$P/bin-f2/xtask
NEW=$(git ls-files -o --exclude-standard tests | grep '\.cpp$')
for m in none 1a 1b 1c 1d 1e 1f 2 3 4 4b 5a 5b 6 7 8; do export KILN_MUT=$m; bash $P/corpus.sh $P/bin-mut/kiln++ $P/mut-$m.log $NEW; echo "$m: $(tail -2 $P/mut-$m.log | head -1 | cut -c1-60) | $(grep '^FAIL\|^ERROR' $P/mut-$m.log | sed 's|.*/||' | tr '\n' ' ')"; done
