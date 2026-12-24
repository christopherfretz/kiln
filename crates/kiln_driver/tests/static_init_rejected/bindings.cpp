// The object of a tuple-like structured binding whose `get` returns a value
// (CWG 3135): folded outside a constant context where the binding is not
// constant-initialized, static data that a start-up function binds; and still
// no constant (`REJECT`).
using size_t = decltype(sizeof 0);
namespace std {
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
}
extern "C" int printf(const char *, ...);
int dynamic() { return 7; }
struct T { int x; };
template <> struct std::tuple_size<const T> { static constexpr size_t value = 3; };
template <size_t I> struct std::tuple_element<I, const T> { using type = const int; };
template <size_t I> constexpr int get(const T &) {
  if (I == 0) return 3;
  if (I == 1) return 1. / 0. > 0 ? __builtin_is_constant_evaluated() ? 1000 : 5000 : 0;
  return dynamic();
}
T t{dynamic()};
const auto &[g_constant, g_folded, g_dynamic] = t;
static const auto &[s_constant, s_folded, s_dynamic] = t;
thread_local const auto &[t_constant, t_folded, t_dynamic] = t;
const int *local(int i) {
  static const auto &[l_constant, l_folded, l_dynamic] = t;
  return i == 0 ? &l_constant : i == 1 ? &l_folded : &l_dynamic;
}
// The same in the storage of an inline function and of a template.
inline const int *inline_local(int i) {
  static const auto &[i_constant, i_folded, i_dynamic] = t;
  return i == 0 ? &i_constant : i == 1 ? &i_folded : &i_dynamic;
}
template <class U> const int *template_local(int i) {
  static const auto &[u_constant, u_folded, u_dynamic] = U(t);
  return i == 0 ? &u_constant : i == 1 ? &u_folded : &u_dynamic;
}
template <class U> const int *template_thread(int i) {
  thread_local const auto &[v_constant, v_folded, v_dynamic] = U(t);
  return i == 0 ? &v_constant : i == 1 ? &v_folded : &v_dynamic;
}
int copy = g_folded;
// `late` has no definition where these are emitted: a start-up function
// stores the object, and a constant after the definition.
constexpr int late();
template <size_t I> constexpr int get(const volatile T &) { return late(); }
template <> struct std::tuple_size<const volatile T> { static constexpr size_t value = 1; };
template <size_t I> struct std::tuple_element<I, const volatile T> { using type = const int; };
volatile const T w{1};
auto &[e_late] = w;
constexpr int late() { return __builtin_is_constant_evaluated() ? 1000 : 5000; }
auto &[e_defined] = w;

#if REJECT == 1
static_assert(g_folded == 5000);
#elif REJECT == 2
constexpr int k = g_folded;
#elif REJECT == 3
static_assert(s_folded == 5000);
#elif REJECT == 4
static_assert(__builtin_constant_p(g_folded));
#else
static_assert(g_constant == 3 && s_constant == 3 && __builtin_constant_p(g_constant));
static_assert(!__builtin_constant_p(g_folded) && !__builtin_constant_p(g_dynamic));
#endif

__attribute__((noinline)) int clobber() {
  volatile int x[64];
  for (int i = 0; i < 64; i++) x[i] = 99;
  return x[3];
}
int main() {
  clobber();
  const int *volatile p[] = {&g_constant, &g_folded, &g_dynamic, &s_constant, &s_folded, &s_dynamic,
                             &t_constant, &t_folded, &t_dynamic, local(0), local(1), local(2),
                             inline_local(0), inline_local(1), inline_local(2),
                             template_local<const T &>(0), template_local<const T &>(1),
                             template_local<const T &>(2), template_thread<const T &>(0),
                             template_thread<const T &>(1), template_thread<const T &>(2),
                             &e_late, &e_defined};
  clobber();
  for (const int *q : p) printf("%d ", *q);
  printf("%d %d %d %d\n", g_folded, s_folded, t_folded, copy);
}
