// A specialization over a closure type is internal for clang and has a guard
// for g++; one over a type of an unnamed namespace has none.
int sink(int);
template <class T> int v = sink(1);
template <class T> inline int iv = sink(1);
template <class T> thread_local int tv = sink(1);
template <class T> struct S {
  static int m;
  static inline int im = sink(2);
  S() { sink(1); }
  ~S() { sink(2); }
  int f() { static int s = sink(3); return s; }
};
template <class T> int S<T>::m = sink(1);
template <class T> struct W {};
auto lam = [] { return 1; };
static auto slam = [] { return 1; };
inline auto ilam = [] { return 1; };
namespace { struct A {}; int own = sink(1); template <class T> int t = sink(1); }
static int fixed = sink(1);
template <class T> static int st = sink(1);
int local() { struct L {}; return v<L> + S<L>::m; }
#define ALL(T) &v<T>, &iv<T>, &tv<T>, &S<T>::m, &S<T>::im
const void* use(int i) {
  S<decltype(lam)> a; S<A> b; a.f(); b.f();
  const void* r[] = {
      ALL(decltype(lam)),
      ALL(decltype(slam)),
      ALL(decltype(ilam)),
      ALL(W<decltype(lam)>),
      ALL(A),
      ALL(W<A>),
      ALL(int),
      &own, &fixed, &t<int>, &st<int>, &t<decltype(lam)>, &st<decltype(lam)>};
  return r[i];
}
