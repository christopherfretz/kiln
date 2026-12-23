cd $B/wp-5606-probes; ./cargo.sh fmt.log fmt --all
./cargo.sh build-mg.log build --profile harness -p kiln_driver --bin kiln | tail -5
grep -q '^rc=0' logs/build-mg.log && mkdir -p bin/mg && cp $B/target-wp-5606/harness/kiln bin/kiln-mg && ln -sf ../kiln-mg bin/mg/kiln++
