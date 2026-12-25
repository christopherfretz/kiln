//@ expect: run
//@ skip(clang): clang names the namespace's own `h` in `late` and prints 3 3 3 3 5 5
//@ args: -O2
//@ unit: Inputs/friend-body-block-declaration-tu2.cpp
//@ stdout: 3 5 3 5 5 7\n
// friend-body-block-declaration-two-tu-run.cpp at -O2, where the other file does not
// emit its `a::h`: this one has to, though the template that calls it stands in
// front of the friend. The second value of each pair is kiln's own. WP-6270.
#include "friend-body-block-declaration-two-tu-run.cpp"
