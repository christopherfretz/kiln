module;
#define VALUE 1
#define CHECK(x) ((void)(x))
#include "td-shared.inc"
export module td_shared_a;
export int from_a() { return all(); }
