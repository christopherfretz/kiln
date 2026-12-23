#!/bin/bash
cd $B/worktrees/wp-5606; source $LEAD/scripts/kiln-env.sh $PWD
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
flock /run/kiln/cargo.lock cargo build --profile harness -p kiln_driver --bin kiln --message-format short; echo "rc=$?"
