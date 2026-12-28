// `template-requirement-braces-order-run.cpp` with the specialization whose
// requirement holds made first: the other one's answer stays (WP-6441).
//@ expect: run
//@ std: c++20
//@ args: -Wno-many-braces-around-scalar-init
//@ stdout: 1 2
#define FIRST
#include "template-requirement-braces-order-run.cpp"
