module;
#define NAME get_a
#define VALUE 1
#include "acc.inc"
export module M;
export int from_m() { return get_a(); }
