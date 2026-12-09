// [expr.new]/2, [dcl.type.auto.deduct]: constrained placeholders in
// new-expressions deduce the placeholder type and verify satisfaction of
// their type-constraint across auto, braced auto, cv-qualified auto,
// auto*, auto S::*, decltype(auto), multi-argument / NTTP concepts,
// placement and parenthesized forms, deferred function template-ids,
// dependent templates, SFINAE, and requires-expressions.
//@ std: c++20
//@ expect: run

namespace std {
using size_t = decltype(sizeof(0));
}
void *operator new(std::size_t, void *p) noexcept { return p; }

template <class T> concept Small = sizeof(T) <= 4;
template <class T> concept IsInt = __is_same(T, int);
template <class T> concept IsConstInt = __is_same(T, const int);
template <class T> concept IsDouble = __is_same(T, double);
template <class T, class U> concept Same = __is_same(T, U);
template <class T, int N = 4> concept Fits = sizeof(T) <= N;
template <class T> concept IsIntFnPtr = __is_same(T, int (*)());

struct S {
  int i;
  double d;
};

template <class T> auto h() { return T(42); }

template <class T> auto make_same(auto x) { return new Same<T> auto(x); }
template <class T> auto make_same_braced(auto x) { return new Same<T> auto{x}; }
template <class T> auto make_same_ptr(auto *x) { return new Same<T> auto *(x); }
template <class T> auto make_same_decltype(auto x) {
  return new Same<T> decltype(auto)(x);
}
template <class T> auto make_same_double() { return new Same<T> auto(2.5); }

template <class T>
constexpr bool can_new_small = requires(T x) { new Small auto(x); };
static_assert(can_new_small<int>);
static_assert(!can_new_small<double>);

template <class T, class U>
constexpr bool can_new_same = requires(U x) { new Same<T> auto(x); };
static_assert(can_new_same<int, int>);
static_assert(!can_new_same<int, double>);

template <class T>
constexpr bool can_new_same_double = requires { new Same<T> auto(1.0); };
static_assert(can_new_same_double<double>);
static_assert(!can_new_same_double<int>);

template <class T>
constexpr bool can_new_paren_lval =
    requires(T x) { new Small decltype(auto)((x)); };
static_assert(!can_new_paren_lval<int>);
static_assert(!can_new_paren_lval<double>);

template <class T>
auto sfinae_probe(T x) -> decltype(new Small auto(x), 1) {
  return 1;
}
int sfinae_probe(...) { return 2; }

int main() {
  int i = 10;
  const int ci = 20;
  double d = 3.5;

  auto p1 = new Small auto(42);
  static_assert(__is_same(decltype(p1), int *));
  if (*p1 != 42) return 1;
  delete p1;

  auto p2 = new Small auto{7};
  static_assert(__is_same(decltype(p2), int *));
  if (*p2 != 7) return 2;
  delete p2;

  auto p3 = new const IsInt auto(9);
  static_assert(__is_same(decltype(p3), const int *));
  if (*p3 != 9) return 3;
  delete p3;

  auto p4 = new Small auto *(&i);
  static_assert(__is_same(decltype(p4), int **));
  if (**p4 != 10) return 4;
  delete p4;

  auto p5 = new const IsInt auto *(&ci);
  static_assert(__is_same(decltype(p5), const int **));
  if (**p5 != 20) return 5;
  delete p5;

  auto p6 = new IsConstInt auto *(&ci);
  static_assert(__is_same(decltype(p6), const int **));
  if (**p6 != 20) return 6;
  delete p6;

  auto p7 = new Small auto S::*(&S::i);
  static_assert(__is_same(decltype(p7), int S::**));
  S s{77, 1.5};
  if (s.*(*p7) != 77) return 7;
  delete p7;

  auto p8 = new Small decltype(auto)(11);
  static_assert(__is_same(decltype(p8), int *));
  if (*p8 != 11) return 8;
  delete p8;

  auto p9 = new IsDouble decltype(auto)(d);
  static_assert(__is_same(decltype(p9), double *));
  if (*p9 != 3.5) return 9;
  delete p9;

  auto p10 = new Same<int> auto(5);
  static_assert(__is_same(decltype(p10), int *));
  if (*p10 != 5) return 10;
  delete p10;

  auto p11 = new Fits<8> auto(2.5);
  static_assert(__is_same(decltype(p11), double *));
  if (*p11 != 2.5) return 11;
  delete p11;

  alignas(int) char buf[sizeof(int)];
  auto p12 = new (buf) Small auto(13);
  static_assert(__is_same(decltype(p12), int *));
  if (*p12 != 13) return 12;

  auto p13 = new (Small auto)(14);
  static_assert(__is_same(decltype(p13), int *));
  if (*p13 != 14) return 13;
  delete p13;

  auto p14 = new (const IsInt auto)(15);
  static_assert(__is_same(decltype(p14), const int *));
  if (*p14 != 15) return 14;
  delete p14;

  auto p15 = new IsIntFnPtr auto(&h<int>);
  static_assert(__is_same(decltype(p15), int (**)()));
  if ((*p15)() != 42) return 15;
  delete p15;

  auto t1 = make_same<int>(100);
  if (*t1 != 100) return 16;
  delete t1;

  auto t2 = make_same_braced<int>(101);
  if (*t2 != 101) return 17;
  delete t2;

  auto t3 = make_same_ptr<int>(&i);
  if (**t3 != 10) return 18;
  delete t3;

  auto t4 = make_same_decltype<int>(102);
  if (*t4 != 102) return 19;
  delete t4;

  auto t5 = make_same_double<double>();
  if (*t5 != 2.5) return 20;
  delete t5;

  if (sfinae_probe(1) != 1) return 21;
  if (sfinae_probe(1.0) != 2) return 22;

  return 0;
}
