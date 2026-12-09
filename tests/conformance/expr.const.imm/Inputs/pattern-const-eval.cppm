export module pce;

int gv = 1;
consteval int sq(int x) { return x * x; }
consteval int bad_ce(bool ok = false) {
  if (!ok) {
    const int* p = nullptr;
    return *p;
  }
  return 0;
}
template <class T> constexpr int esc_int() { return sq(gv); }

export template <class T> int if_constexpr_decl() {
  if constexpr (const int a = (sizeof(T) ? 1 : bad_ce())) {
    if constexpr (const int b = (sizeof(T) ? 1 : (&bad_ce)(false))) {
      if constexpr (const int c = (sizeof(T) ? 1 : esc_int<int>())) {
        return a + b + c;
      }
    }
  }
  return 0;
}
