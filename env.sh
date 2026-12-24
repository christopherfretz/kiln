# Sourced by the scripts beside it. One variable places everything:
#   KILN_BUILD   a directory on a fast disk outside every checkout: worktrees/, target-<worktree>/, gcc16/, llvm22cxx19/, arm-headers/
#   KILN_RUN     optional prefix for a cargo call (a job-slot wrapper of the host); empty = cargo itself
export KILN_BUILD="${KILN_BUILD:?set KILN_BUILD to a directory outside the checkouts}" KILN_RUN="${KILN_RUN:-}"
export KILN_GCC="${KILN_GCC:-$KILN_BUILD/gcc16/usr/local/bin/g++}"
