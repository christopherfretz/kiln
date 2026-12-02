#include "var-template-decltype-hdr.h"

int run_deferred_tu1() { return ns_deferred::vt<int>() + ta_deferred<int>(); }
int run_constexpr_tu1() { return ns_constexpr::xvt<int>() + ta_constexpr<int>(); }
int bump_counter_tu1() { return ++counter<int>.n; }
