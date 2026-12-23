# dd.sh <out> <head kiln++> <paths...>
source $LEAD/scripts/kiln-env.sh $B/worktrees/wp-5613; cd $B/worktrees/wp-5613
export DD_OUT=$1 DD_HEAD=$2 DD_MAIN=$B/bin/main-15068a2d8/kiln++ DD_ROOT=$PWD; shift 2; mkdir -p $DD_OUT/log $DD_OUT/diff
nice $B/wp-5613-probes/bin/xtask test --no-oracle --no-gcc --compiler ${DD_WRAP:-$B/wp-5613-probes/r2/dd.py} "$@"; echo "rc=$?"
