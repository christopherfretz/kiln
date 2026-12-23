export module m;
export constexpr int f(int);
export inline int bcp_a() { const int v = f(0); return __builtin_constant_p(v) ? 30 : 55; }
export inline int bcp_s() { static const int v = f(0); return __builtin_constant_p(v) ? 30 : 55; }
export inline int ice_a() { const int v = f(0); return v; }
export inline int ice_s() { static const int v = f(0); return v; }
export constexpr int f(int) { return __builtin_is_constant_evaluated() ? 1 : 2; }
