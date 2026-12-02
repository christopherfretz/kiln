#include "h.h"
template<> inline int C<int>::f(int x);
int t1(){ return C<int>{}.f(); }
template<> inline int C<int>::f(int x) { return x + call([]{return 10;}); }
