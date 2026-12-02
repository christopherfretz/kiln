#include "h.h"
template<> inline int C<int>::f(int x) { return x + call([]{return 10;}); }
int t1();
int main(){ int a = t1(), b = C<int>{}.f(); return a == 11 && b == 11 ? 0 : 10*(a!=11) + (b!=11); }
