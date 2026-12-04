// Second TU for ../alias-linkage-name-wp4096-run.cpp (WP-4096).
#include "alias-linkage-name-wp4096.h"

int tu2_ua(UA a) { return a.f(); }
int tu2_ue(UE e) { return (int)e; }
int tu2_na(N::NA a) { return a.f(); }
int tu2_ne(N::NE e) { return (int)e; }
int tu2_ub(O::UB b) { return b.g(); }
int tu2_ube(O::UBE e) { return (int)e; }
int tu2_ot(OT<int>::UB b) { return b.g(); }
int tu2_ote(OT<int>::UBE e) { return (int)e; }
