#define WITH_UNRELATED_ALIAS
#include "dependent-alias-pack-grouping.h"

template<class T> int n2(Q<T, 1, 2>) { return 17; }
template<class T> int nq(NQ<T, 1, 2>) { return 25; }
template int n2<int>(X<1L, 2L>);
template int nq<int>(ns::NW<1L, 2L>);
