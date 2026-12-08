// [expr.const]/22: manifestly constant-evaluated contexts substituted during
// template instantiation (concepts, requires-clauses, _BitInt widths, case
// labels, bit-field widths, noexcept-specifiers, explicit-specifiers, and
// alignas) must stay in a constant-evaluated context so non-evaluated
// consteval or escalated immediate calls in shared or rebuilt subexpressions
// are not treated as immediate invocations (WP-4927).
//@ expect: compile-ok
//@ strict-diags
int gv = 1;
consteval int sq(int x) { return x * x; }
consteval int bad_ce() {
  const int* p = nullptr;
  return *p;
}
template <class T> consteval int dep_bad(T) {
  const int* p = nullptr;
  return *p;
}
template <class T> constexpr int esc_int() { return sq(gv); }

template <class T>
concept C_shared = (sizeof(T) ? (true ? 1 : bad_ce()) : 1) == 1 &&
                   (sizeof(T) ? (true ? 1 : (&bad_ce)()) : 1) == 1 &&
                   (sizeof(T) ? (true ? 1 : esc_int<int>()) : 1) == 1;

template <class T>
concept C_dep = (sizeof(T) ? (true ? 1 : dep_bad(T{})) : 1) == 1;

static_assert(C_shared<int>);
static_assert(C_dep<int>);

template <class T>
requires ((sizeof(T) ? (true ? 1 : bad_ce()) : 1) == 1 &&
          (sizeof(T) ? (true ? 1 : (&bad_ce)()) : 1) == 1 &&
          (sizeof(T) ? (true ? 1 : esc_int<int>()) : 1) == 1 &&
          (sizeof(T) ? (true ? 1 : dep_bad(T{})) : 1) == 1)
int rq_head() { return 1; }

template <class T>
requires ((true ? 1 : bad_ce()) == 1)
int rq_nondep() { return 1; }

template <class T>
int rq_trailing()
requires ((sizeof(T) ? (true ? 1 : bad_ce()) : 1) == 1 &&
          (sizeof(T) ? (true ? 1 : dep_bad(T{})) : 1) == 1)
{ return 1; }

template <class T>
concept C_nested_req = requires {
  requires (sizeof(T) ? (true ? 1 : bad_ce()) : 1) == 1;
  requires (sizeof(T) ? (true ? 1 : dep_bad(T{})) : 1) == 1;
};
static_assert(C_nested_req<int>);

template <class T> struct S_bitint {
  _BitInt(sizeof(T) ? 16 : bad_ce()) a;
  _BitInt(sizeof(T) ? 16 : (&bad_ce)()) b;
  _BitInt(sizeof(T) ? 16 : esc_int<int>()) c;
  _BitInt(sizeof(T) ? 16 : dep_bad(T{})) d;
};

template <class T> int f_case(int x) {
  switch (x) {
    case (sizeof(T) ? (true ? 1 : bad_ce()) : 2): return 1;
    case (sizeof(T) ? (true ? 3 : (&bad_ce)()) : 4): return 2;
    case (sizeof(T) ? (true ? 5 : esc_int<int>()) : 6): return 3;
    case (sizeof(T) ? (true ? 7 : dep_bad(T{})) : 8): return 4;
    default: return 0;
  }
}

template <class T>
void f_noexcept() noexcept(sizeof(T) > 0 || (true ? true : (bool)bad_ce()) ||
                           (true ? true : (bool)esc_int<int>()) ||
                           (true ? true : (bool)dep_bad(T{}))) {}

template <class T> struct S_expl {
  explicit(sizeof(T) > 0 || (true ? true : (bool)bad_ce()) ||
           (true ? true : (bool)esc_int<int>()) ||
           (true ? true : (bool)dep_bad(T{})))
  S_expl(int) {}
};

template <class T> struct alignas(sizeof(T) ? (true ? 8 : bad_ce()) : 8) S_align {
  int x;
};

template <class T> struct alignas(sizeof(T) ? (true ? 8 : dep_bad(T{})) : 8) S_align_dep {
  int x;
};

template <class T> struct S_bf {
  int a : (true ? 1 : bad_ce());
  int b : (sizeof(T) ? (true ? 1 : (&bad_ce)()) : 1);
  int c : (true ? 1 : esc_int<int>());
  int d : (sizeof(T) ? (true ? 1 : dep_bad(T{})) : 1);
};

int main() {
  S_bitint<int> bi{};
  S_expl<int> e(1);
  S_align<int> al{};
  S_align_dep<int> ald{};
  S_bf<int> bf{};
  f_noexcept<int>();
  return f_case<int>(1) + rq_head<int>() + rq_nondep<int>() + rq_trailing<int>() +
         (int)bi.a + al.x + ald.x + bf.a - 4;
}
