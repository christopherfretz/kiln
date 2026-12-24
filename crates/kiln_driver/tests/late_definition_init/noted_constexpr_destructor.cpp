// The check of a `constexpr` destructor evaluates the initializer at the declaration, also where the variable is
// emitted at the end of the unit; an initializer list is folded again there.
constexpr int f();
struct H { int n; constexpr H(int x) : n(x) {} constexpr ~H() {} };
struct Part { constexpr ~Part() {} };
struct Implicit { int n; Part part; constexpr Implicit(int x) : n(x) {} };
struct List { int n; constexpr ~List() {} };
struct Runtime { int n; constexpr Runtime(int x) : n(x) {} ~Runtime() {} };
#define LATE (1.0 / 0.0 > 0 ? 4 : 0) + __builtin_constant_p(f())
template <class T> auto *in_template() {
  static H h(LATE);
  return &h;
}
// Its body is instantiated at the end of the unit, after the definition of `f`.
template <class T> H *at_end() {
  static H h(LATE);
  return &h;
}
inline auto *in_inline() {
  static const Implicit h(LATE);
  return &h;
}
inline auto *in_list() {
  static List h{LATE};
  return &h;
}
inline auto *at_run_time() {
  static Runtime h(LATE);
  return &h;
}
// The destructor of a `const` object reads the value: it is constant, so the list waits for its use.
struct Reads { int n; constexpr ~Reads() { if (n == 77) throw 1; } };
static const Reads waits = {LATE};
static Reads started = {LATE};
int read(const Reads &r) { return r.n; }
int before() { return in_template<int>()->n + at_end<int>()->n * 3; }
constexpr int f() { return 10; }
int main() {
  return before() + in_template<long>()->n * 2 + in_inline()->n + in_list()->n + at_run_time()->n +
         read(waits) * 5 + read(started) * 5;
}
