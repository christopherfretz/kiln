// [expr.const]/22: manifestly constant-evaluated contexts substituted during
// template instantiation (case labels, bit-field widths, noexcept-specifiers,
// explicit-specifiers, alignas, and pack indexing) must stay in a
// constant-evaluated context so non-evaluated consteval or escalated immediate
// calls in shared or rebuilt subexpressions are not treated as immediate
// invocations (WP-4927).
//@ expect: compile-ok
//@ strict-diags
int gv = 1;
consteval int sq(int x) { return x * x; }
consteval int bad_ce() {
  const int* p = nullptr;
  return *p;
}
template <class T> constexpr int esc_int() { return sq(gv); }

template <class T> int f_case(int x) {
  switch (x) {
    case (sizeof(T) ? (true ? 1 : bad_ce()) : 2): return 1;
    case (sizeof(T) ? (true ? 3 : (&bad_ce)()) : 4): return 2;
    case (sizeof(T) ? (true ? 5 : esc_int<int>()) : 6): return 3;
    default: return 0;
  }
}

template <class T>
void f_noexcept() noexcept(sizeof(T) > 0 || (true ? true : (bool)bad_ce()) ||
                           (true ? true : (bool)esc_int<int>())) {}

template <class T> struct S_expl {
  explicit(sizeof(T) > 0 || (true ? true : (bool)bad_ce()) ||
           (true ? true : (bool)esc_int<int>()))
  S_expl(int) {}
};

template <class T> struct alignas(sizeof(T) ? (true ? 8 : bad_ce()) : 8) S_align {
  int x;
};

template <class T> struct S_bf {
  int a : (true ? 1 : bad_ce());
  int b : (sizeof(T) ? (true ? 1 : (&bad_ce)()) : 1);
  int c : (true ? 1 : esc_int<int>());
};

template <class... Ts>
using Pick = Ts...[sizeof...(Ts) ? (true ? 0 : bad_ce()) : 0];

int main() {
  S_expl<int> e(1);
  S_align<int> al{};
  S_bf<int> bf{};
  f_noexcept<int>();
  Pick<int, double> p = 0;
  return f_case<int>(1) + al.x + bf.a + p;
}
