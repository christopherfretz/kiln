// [basic.lookup.qual.general]/2-3, [temp.dep.constexpr]/2, [temp.alias]/2: conditions that need an
// operand of their own. `noexcept(e)` is open with a cast or a `delete` of something not known; a
// `volatile` or floating variable is no constant, so its initializer does not count; `throw e` has
// the value of nothing; an alias template counts the arguments that the type it names mentions,
// through its default arguments and through an alias template given for a template template
// parameter. Open: `N` in `a[E]->N::B::m()` is looked up again at the instantiation (50);
// otherwise it is the definition's (4), as in clang 19 and 22 (WP-6021).
//@ expect: run
//@ skip(gcc): keeps the definition's `N` in most rows
//@ std: c++20
//@ stdout: 9 open, 10 settled
extern "C" int printf(const char *, ...);
namespace std {
template <class E> class initializer_list {
  const E *p;
  decltype(sizeof(0)) n;
public:
  constexpr decltype(sizeof(0)) size() const { return n; }
};
}
using List = std::initializer_list<decltype(sizeof 0)>;
struct B1 { int m() { return 4; } };
struct B2 { int m() { return 50; } };
namespace N { using B = B1; }
struct X : B2 { struct N { using B = B2; }; };
struct Td { Td(int) noexcept {} ~Td() noexcept(false) {} };
struct X0 { virtual ~X0() {} };
struct X1 : X0 {};
inline int throws() { return 0; }
inline int gn(int) noexcept { return 0; }
inline int gtd(int, Td) noexcept { return 0; }
template <class U> using Id = U;
template <class> using Al = int;
template <class U> struct Bx {};
template <class A, class... B> struct Pr {};
template <class U, class V = Id<U>> using Unused = int;
template <class U, template <class> class F, template <class> class G = F> using Given = G<U>;
template <template <class> class F, class U, class V> using First = F<U>;
template <template <class...> class F, class U, class... V> using All = F<U, V...>;
template <class A, class... B> using Pack = Pr<A, B...>;
// R(name, index, declarations)
#define OPEN(R)                                                                               \
  R(dynamic, k[0], int k[noexcept(dynamic_cast<X1 &>(*b)) + 1] = {})                          \
  R(delete_, k[0], int k[noexcept(delete q) + 1] = {})                                        \
  R(temporary_argument, k[0], int k[noexcept(gtd(i, 0)) + 1] = {})                            \
  R(destroyed, k[0], typedef int In; int k[noexcept(q->~In()) + 1] = {})                      \
  R(destroyed_settled, k[0],                                                                  \
    typedef int In; int k[noexcept(((throws(), j).~In(), gn(i))) + 1] = {})                   \
  R(list_value, k[0], int k[List{sizeof(h.z)}.size()] = {})                                   \
  R(given, k, Given<__typeof__(h.z), Id> k = 0)                                               \
  R(given_used, k[0], int k[sizeof(First<Bx, __typeof__(h.z), int>)] = {})                    \
  R(given_pack, k[0], int k[sizeof(All<Pack, __typeof__(h.z), int>)] = {})
#define SETTLED(R)                                                                            \
  R(dynamic_pointer, k[0], int k[noexcept(dynamic_cast<X1 *>(b)) + 1] = {})                   \
  R(volatile_, k[0], const volatile int c = sizeof(h.z); int k[c]; k[0] = 0)                  \
  R(floating, k[0], const double c = sizeof(h.z); int k[(int)c]; k[0] = 0)                    \
  R(throw_, k[0], int k[true ? 1 : throw sizeof(h.z)] = {})                                   \
  R(throw_first, k[0], int k[true ? 1 : (throw sizeof(h.z), 1)] = {})                         \
  R(unused_default, k, Unused<__typeof__(h.z)> k = 0)                                         \
  R(given_unused, k, Given<__typeof__(h.z), Al> k = 0)                                        \
  R(given_other, k[0], int k[sizeof(First<Bx, int, __typeof__(h.z)>)] = {})                   \
  R(static_, s(), ) R(static_argument, s1(j), )

template <class T> struct C : T, B1 {
  struct H { int z; int *q; X0 *b; };
  static int s() { return 0; }
  static int s1(int) { return 0; }
#define R(name, index, ...)                                                                       \
  int name(H h) {                                                                                 \
    C *a[8] = {this, this, this, this, this, this, this, this};                                   \
    int j = 0;                                                                                    \
    auto i = h.z;                                                                                 \
    auto q = h.q;                                                                                 \
    auto b = h.b;                                                                                 \
    __VA_ARGS__;                                                                                  \
    return a[index]->N::B::m();                                                                   \
  }
  OPEN(R)
  SETTLED(R)
#undef R
};

int main() {
  C<X> c;
  int z = 0;
  X1 x;
  C<X>::H h{0, &z, &x};
  int open = 0, settled = 0;
#define R(name, ...)                                                                              \
  if (int r = c.name(h); r == 50) ++open; else printf(#name ": %d, not 50\n", r);
  OPEN(R)
#undef R
#define R(name, ...)                                                                              \
  if (int r = c.name(h); r == 4) ++settled; else printf(#name ": %d, not 4\n", r);
  SETTLED(R)
  printf("%d open, %d settled\n", open, settled);
}
