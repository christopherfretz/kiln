//@ expect: run
//@ std: c++20
// WP-6511: a variable template specialization or static data member with a
// placeholder type starts after what its initializer reads, whatever each side is
// declared with and wherever it was named first. The program returns the number of
// the first pair, or of the group, that reads 0.
#define X
#include "Inputs/var-template-auto-chain.h"
#include "Inputs/var-template-auto-chain-check.h"
