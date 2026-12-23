# cens.sh <kiln++> <name> <test files...>: census of only these tests, in the private root cx/; table to cens/<name>.txt
[ -n "$CARGO_HOME$RUSTUP_HOME" ] || { echo "source kiln-env.sh first"; exit 1; }
P=$B/wp-5613-probes; W=$B/worktrees/wp-5613; K=$1; N=$2; shift 2; R=$P/cx; ulimit -v 8388608 -c 0
find $R -mindepth 1 -delete 2>/dev/null; mkdir -p $R/tests/conformance/written_refs $R/xtask $P/r2/cens; cp $W/Cargo.toml $R/; cp -r $W/tests/written_refs_census $R/tests/
for f in "$@"; do cp -r $f $R/tests/conformance/written_refs/; done
cd $R; nice -n 15 timeout 900 $P/r2/xtask-cx written-refs census --verify --update --suite conformance --compiler $K > $P/r2/cens/$N.log 2>&1; echo "$N rc=$?"
cp $R/tests/written_refs_census/conformance-written-refs.txt $P/r2/cens/$N.txt; head -2 $P/r2/cens/$N.txt
