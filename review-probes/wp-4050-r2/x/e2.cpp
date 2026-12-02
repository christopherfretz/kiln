#include "e.h"
template<> int C<int>::f(int x) { return x + call([]{return 10;}); }
int e1();
int main(){ return e1() == 11 && C<int>{}.f() == 11 ? 0 : 1; }
