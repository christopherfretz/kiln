#ifndef PATTERN_CONST_EVAL_H
#define PATTERN_CONST_EVAL_H

inline int gv = 1;
consteval int sq(int x) { return x * x; }
consteval int bad_ce(bool ok = false) {
  if (!ok) {
    const int* p = nullptr;
    return *p;
  }
  return 0;
}
template <class T> constexpr int esc_int() { return sq(gv); }

template <class T> struct LoopHints {
  int f(int n) {
    int s = 0;
    #pragma clang loop unroll_count(sizeof(T) ? 2 : bad_ce())
    for (int i = 0; i < n; ++i) s += i;
    return s;
  }
  int g(int n) {
    int s = 0;
    #pragma unroll(sizeof(T) ? 2 : (&bad_ce)(false))
    for (int i = 0; i < n; ++i) s += i;
    return s;
  }
  int h(int n) {
    int s = 0;
    #pragma clang loop interleave_count(sizeof(T) ? 2 : esc_int<int>())
    for (int i = 0; i < n; ++i) s += i;
    return s;
  }
};

template <class T> int if_constexpr_decl() {
  if constexpr (const int x = (sizeof(T) ? 1 : bad_ce())) {
    return x;
  }
  return 0;
}

#endif
