export module pce_loop;

consteval int bad_ce(bool ok = false) {
  if (!ok) {
    const int* p = nullptr;
    return *p;
  }
  return 0;
}

export template <class T> struct LoopHints {
  int f(int n) {
    int s = 0;
    #pragma clang loop unroll_count(sizeof(T) ? 2 : bad_ce())
    for (int i = 0; i < n; ++i) s += i;
    return s;
  }
  int g(int n) {
    int s = 0;
    #pragma unroll(sizeof(T) ? 2 : bad_ce())
    for (int i = 0; i < n; ++i) s += i;
    return s;
  }
};
