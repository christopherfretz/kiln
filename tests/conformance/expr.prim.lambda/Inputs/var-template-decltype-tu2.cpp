#include "var-template-decltype-hdr.h"

int run_deferred_tu2() { return tb_deferred<int>(); }
int run_constexpr_tu2() { return tb_constexpr<int>(); }
int bump_counter_tu2() { return ++counter<int>.n; }
