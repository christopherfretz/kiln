#include <bits/stdc++.h>
constexpr int wp_f(int);
extern const int wp_a, wp_b; constexpr const int& wp_pick(int);
int wp_g(){ const int wp_v=wp_f(0); return +wp_v; }
template<class T> int wp_t(){ const T wp_tv=wp_f(T()); return +wp_tv; }
int wp_u(){ return wp_t<int>(); }
int wp_r(){ const int& wp_rv=wp_pick(0); return wp_rv; }
constexpr int wp_f(int){ return __builtin_is_constant_evaluated()?30:55; }
constexpr const int& wp_pick(int){ return __builtin_is_constant_evaluated()?wp_a:wp_b; }
extern const int wp_a=30,wp_b=55;
