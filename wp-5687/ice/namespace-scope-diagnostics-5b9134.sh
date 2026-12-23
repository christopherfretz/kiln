# Crash reproducer for kiln 1.4.0 (20ed56e4cd65)
# Original command: $B/bin/main-301d44dbb/kiln++ -w -std=c++23 -fclang-compat=19 -fsyntax-only $B/worktrees/wp-5604/tests/conformance/ext.gnu.compound.literal/namespace-scope-diagnostics.cpp
# Working directory: $B/wp-5687-probes
cd $B/wp-5687-probes
$B/bin/main-301d44dbb/kiln++ -w -std=c++23 -fclang-compat=19 -fsyntax-only $B/wp-5687-probes/ice/namespace-scope-diagnostics-5b9134.ii
