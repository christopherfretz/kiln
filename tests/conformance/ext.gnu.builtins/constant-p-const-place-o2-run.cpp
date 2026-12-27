// WP-6413: see Inputs/constant-p-const-place.h; at -O2.
//@ expect: run
//@ std: c++20
//@ args: -O2
//@ stdout: 00/0 00/0 00/0 00/0 00/0 00/0 00/0 00/0 00/0 | 11/1 11/1 11/1 11/1 11/1 | 00/0 00/0 00/0 00/0 00/0 | 11/1 11/1 11/1 end
#include "Inputs/constant-p-const-place.h"
