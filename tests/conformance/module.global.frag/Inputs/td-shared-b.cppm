module;
#define VALUE 2
#define CHECK(x) ((void)(0))
#include "td-shared.inc"
export module td_shared_b;
export int from_b() { return all(); }
