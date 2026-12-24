// [temp.over.link]/6, [temp.constr.decl]: a template-head that gives a
// concept a non-dependent constant argument is equivalent to the same head
// written again: one template for each kind of constant, whose definition
// the call needs. clang 19 and 22 and GCC 13 and 16 agree (WP-6030).
//@ expect: run
//@ std: c++20
//@ stdout: 17
constexpr int k = 1;
enum class E { a, b };
enum U { ua, ub };
struct L { int v; };
constexpr int fn(int x) { return x; }
int obj;

template <class T, int N> concept c_int = sizeof(T) > 0;
template <class T> requires c_int<T, 1> int f_int(T);
template <class T> requires c_int<T, 1> int f_int(T) { return 1; }

template <class T, long N> concept c_long = sizeof(T) > 0;
template <class T> requires c_long<T, 1> int f_long(T);
template <class T> requires c_long<T, 1> int f_long(T) { return 1; }

template <class T, bool N> concept c_bool = sizeof(T) > 0;
template <class T> requires c_bool<T, true> int f_bool(T);
template <class T> requires c_bool<T, true> int f_bool(T) { return 1; }

template <class T, char N> concept c_char = sizeof(T) > 0;
template <class T> requires c_char<T, 'a'> int f_char(T);
template <class T> requires c_char<T, 'a'> int f_char(T) { return 1; }

template <class T, int N> concept c_neg = sizeof(T) > 0;
template <class T> requires c_neg<T, -1> int f_neg(T);
template <class T> requires c_neg<T, -1> int f_neg(T) { return 1; }

template <class T, E N> concept c_scoped = sizeof(T) > 0;
template <class T> requires c_scoped<T, E::b> int f_scoped(T);
template <class T> requires c_scoped<T, E::b> int f_scoped(T) { return 1; }

template <class T, U N> concept c_unscoped = sizeof(T) > 0;
template <class T> requires c_unscoped<T, ub> int f_unscoped(T);
template <class T> requires c_unscoped<T, ub> int f_unscoped(T) { return 1; }

template <class T, unsigned long N> concept c_size = sizeof(T) > 0;
template <class T> requires c_size<T, sizeof(int)> int f_size(T);
template <class T> requires c_size<T, sizeof(int)> int f_size(T) { return 1; }

template <class T, int N> concept c_var = sizeof(T) > 0;
template <class T> requires c_var<T, k> int f_var(T);
template <class T> requires c_var<T, k> int f_var(T) { return 1; }

template <class T, int N> concept c_call = sizeof(T) > 0;
template <class T> requires c_call<T, fn(1)> int f_call(T);
template <class T> requires c_call<T, fn(1)> int f_call(T) { return 1; }

template <class T, int *N> concept c_null = sizeof(T) > 0;
template <class T> requires c_null<T, nullptr> int f_null(T);
template <class T> requires c_null<T, nullptr> int f_null(T) { return 1; }

template <class T, int *N> concept c_addr = sizeof(T) > 0;
template <class T> requires c_addr<T, &obj> int f_addr(T);
template <class T> requires c_addr<T, &obj> int f_addr(T) { return 1; }

template <class T, int &N> concept c_ref = sizeof(T) > 0;
template <class T> requires c_ref<T, obj> int f_ref(T);
template <class T> requires c_ref<T, obj> int f_ref(T) { return 1; }

template <class T, L N> concept c_cls = sizeof(T) > 0;
template <class T> requires c_cls<T, L{1}> int f_cls(T);
template <class T> requires c_cls<T, L{1}> int f_cls(T) { return 1; }

template <class T, auto N> concept c_deduced = sizeof(T) > 0;
template <class T> requires c_deduced<T, 1> int f_deduced(T);
template <class T> requires c_deduced<T, 1> int f_deduced(T) { return 1; }

template <class T, auto N> concept c_deduced_long = sizeof(T) > 0;
template <class T> requires c_deduced_long<T, 1L> int f_deduced_long(T);
template <class T> requires c_deduced_long<T, 1L> int f_deduced_long(T) { return 1; }

template <class T, int N> concept c_arith = sizeof(T) > 0;
template <class T> requires c_arith<T, 2 - 1> int f_arith(T);
template <class T> requires c_arith<T, 2 - 1> int f_arith(T) { return 1; }

extern "C" int printf(const char *, ...);
int main() {
  int n = 0;
  n += f_int(0);
  n += f_long(0);
  n += f_bool(0);
  n += f_char(0);
  n += f_neg(0);
  n += f_scoped(0);
  n += f_unscoped(0);
  n += f_size(0);
  n += f_var(0);
  n += f_call(0);
  n += f_null(0);
  n += f_addr(0);
  n += f_ref(0);
  n += f_cls(0);
  n += f_deduced(0);
  n += f_deduced_long(0);
  n += f_arith(0);
  printf("%d\n", n);
}
