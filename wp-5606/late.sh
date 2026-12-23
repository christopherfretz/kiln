cd $B/wp-5606-probes; ./cargo.sh fmt.log fmt --all; TAIL=30 ./cargo.sh g-late.log test -p kiln_driver --test late_definition_locals
