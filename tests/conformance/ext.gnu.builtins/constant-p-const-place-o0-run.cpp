// WP-6413: see Inputs/constant-p-const-place.h; at -O0.
//@ expect: run
//@ std: c++20
//@ args: -O0
//@ stdout: 00/0 00/0 00/0 00/0 00/0 00/0 00/0 00/0 00/0 | 00/1 00/1 00/1 00/1 00/1 | 00/0 00/0 00/0 00/0 00/0 | 00/1 00/1 00/1 end
#include "Inputs/constant-p-const-place.h"
