#include <bits/stdc++.h>
constexpr int f(int);
template<class T> auto t(){ const int v=f(0); return +v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int wp_main(){ return t<int>()+t<long>()/5; }
