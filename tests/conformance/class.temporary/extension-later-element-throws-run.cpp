// [except.ctor]/2, [class.temporary]/6: a temporary that a nested element
// of an aggregate extends is destroyed when a later element's initializer,
// or an index behind the aggregate, throws or leaves the initialization,
// exactly once, and after the object when nothing does. A temporary that is
// not extended still dies at the end of the full-expression. (clang 19 and
// 22 leak the temporary: docs/status/deviations.md.)
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 never destroy the temporary
//@ skip(gcc): GCC 16 destroys it (twice when `bind` or `Late` throws; not in `leave`); its order without a throw differs
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~thrower ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~thrower ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~2 ~1 ~10 |
//@ stdout: ~2 ~1 ~10 caught |
//@ stdout: - ~20 ~2 ~1 ~10 |
//@ stdout: ~2 ~1 ~10 caught |
//@ stdout: - ~20 ~2 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~3 ~10 caught |
//@ stdout: - ~20 ~3 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~2 ~1 ~10 caught |
//@ stdout: - ~20 ~2 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~thrower ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~2 ~1 ~10 caught |
//@ stdout: ~2 - ~20 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: - ~20 ~1 ~10 |
//@ stdout: ~2 ~1 ~10 caught |
//@ stdout: - ~20 ~2 ~1 ~10 |
//@ stdout: ~2 ~1 ~10 caught |
//@ stdout: - ~20 ~2 ~1 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: ~1 - ~20 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: ~1 - ~20 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: ~1 - ~20 ~10 |
//@ stdout: ~1 ~10 caught |
//@ stdout: ~1 - ~20 ~10 |
//@ stdout: ~1 ~10 1 |
//@ stdout: ~20 ~1 ~10 5 |
extern "C" int printf(const char *, ...);
int made, gone, twice;
struct Y {
  int v;
  Y *self;
  Y(int v) : v(v), self(this) { ++made; }
  Y(const Y &o) : v(o.v), self(this) { ++made; }
  ~Y() {
    if (self != this) ++twice;
    self = nullptr;
    ++gone;
    printf("~%d ", v);
  }
};
Y mk(int i) { return Y(i); }
int th(int i) { if (i) throw i; return 0; }
struct Thrower { int k; Thrower(int i) : k(i) { if (i) throw i; } ~Thrower() { printf("~thrower "); } };
struct A { const Y &r; };
struct AI { A a; int k; };
struct AT { A a; Thrower t; };
struct Deep { AI a; int k; };
struct DD { Deep d; int k; };
struct Arr { A a[2]; int k; };
struct Der : A { int k; };
struct Own { Y y; A a; int k; };
struct RefA { const A &a; int k; };
struct RR { RefA a; int k; };
struct S { A a; int arr[2]; };
int (S::*pm(int i))[2] { th(i); return &S::arr; }
int use(const AI &, int k) { return k; }
struct Two { const Y &r; const Y &s; int k; };
struct Late { int i; int v() const { return 1; } ~Late() noexcept(false) { if (i) throw i; } };
struct Tuple { A a; int k; };
namespace std {
using size_t = decltype(sizeof 0);
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
template <> struct tuple_size<const Tuple> { static constexpr int value = 2; };
template <size_t I> struct tuple_element<I, const Tuple> { using type = int; };
}
int bind;
template <std::size_t I> int get(const Tuple &) { return th(bind); }
template <class T, class U> struct G { T m; U k; };
template <class T, class U> G(T, U) -> G<T, U>;
#define L(i) [&z = static_cast<const Y &>(mk(i))] {}
void check() {
  printf("%s|\n", made == gone && twice == 0 ? "" : "COUNT ");
  made = gone = twice = 0;
}
// Each form with a later element that throws and with one that does not.
#define T(...)                                                                 \
  for (int i = 1; i >= 0; --i) {                                               \
    try {                                                                      \
      Y a(10);                                                                 \
      __VA_ARGS__;                                                             \
      Y b(20);                                                                 \
      printf("- ");                                                            \
    } catch (int) { printf("caught "); }                                       \
    check();                                                                   \
  }
template <class A2> void tmpl() { T(A2 x{{mk(1)}, th(i)}) }
int leave(int i) {
  Y a(10);
  AI x{{mk(1)}, ({ if (i) return 1; 5; })};
  Y b(20);
  return x.k;
}
int main() {
  T(AI x{{mk(1)}, th(i)})
  T(AI x{A{mk(1)}, th(i)})
  T(AI x = AI{A{mk(1)}, th(i)})
  T(const AI &x = AI{{mk(1)}, th(i)})
  T(AT x{{mk(1)}, Thrower(i)})
  T(AT x{{mk(1)}, i})
  T(Deep x{{{mk(1)}, 1}, th(i)})
  T(Deep x{{{mk(1)}, th(i)}, 1})
  T(DD x{{{{mk(1)}, 1}, 2}, th(i)})
  T(A x[2]{{mk(1)}, {(th(i), mk(2))}})
  T(AI x[2]{{{mk(1)}, 1}, {{mk(2)}, th(i)}})
  T(Arr x{{{mk(1)}, {mk(2)}}, th(i)})
  T(Der x{{mk(1)}, th(i)})
  T(Own x{mk(3), {mk(1)}, th(i)})
  T(RR x{{A{mk(1)}, 1}, th(i)})
  T(AI x{a.v ? A{mk(1)} : A{mk(2)}, th(i)})
  T(AI x[]({{mk(1)}, 1}, {{mk(2)}, th(i)}))
  T(auto g = G{L(1), th(i)})
  T(G g{L(1), th(i)})
  T(G g{L(1), Thrower(i)})
  T(G g{G{L(1), 1}, th(i)})
  T(const auto &g = G{L(1), th(i)})
  T(auto [m, k] = G{L(1), th(i)})
  T(auto g = [k = G{L(1), th(i)}] {})
  T(auto g = [k = L(1), n = th(i)] {})
  T(auto g = [k = AI{{mk(1)}, 1}, n = th(i)] {})
  T(auto g = [&z = static_cast<const Y &>(mk(1)), n = th(i)] {})
  tmpl<AI>();
  // Evaluated after the aggregate, but not one of its elements.
  T(const int &x = S{{mk(1)}, {1, 2}}.arr[th(i)])
  T(const int &x = (a.v ? S{{mk(1)}, {1, 2}} : S{{mk(2)}, {1, 2}}).arr[th(i)])
  T(const auto &x = S{{mk(1)}, {1, 2}}.*pm(i))
  T(AI x{{mk(1)}, use({{mk(2)}, 1}, th(i))})
  T(bind = i; const auto &[m, k] = Tuple{{mk(1)}, 1})
  // A destructor throws at the end of the full-expression.
  T(AI x[2]{{{mk(1)}, 1}, {{mk(2)}, Late{i}.v()}})
  T(Two x{mk(1), mk(2), Late{i}.v()})
  // Not extended: the end of the full-expression.
  T(AI x({mk(1)}, th(i)))
  T(AI x{A(mk(1)), th(i)})
  T(int n = AI{{mk(1)}, th(i)}.k; (void)n)
  T(delete new AI{{mk(1)}, th(i)})
  for (int i = 1; i >= 0; --i) {
    printf("%d ", leave(i));
    check();
  }
}
