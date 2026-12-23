#!/bin/bash
cd $B/wp-5606-probes; echo "HEAD $(git -C $B/worktrees/wp-5606 rev-parse HEAD)"
TAIL=2 ./cargo.sh build-h.log build --profile harness -p kiln_driver --bin kiln; grep -q '^rc=0' logs/build-h.log || exit 1
cp $B/target-wp-5606/harness/kiln bin/kiln-h; for d in g f m gpp; do ln -sfn ../kiln-h bin/$d/kiln++; done; echo BUILT
TAIL=4 ./cargo.sh build-x.log build -p xtask; TAIL=6 ./cargo.sh h-driverlib.log test -p kiln_driver --lib; echo BUILDDONE
