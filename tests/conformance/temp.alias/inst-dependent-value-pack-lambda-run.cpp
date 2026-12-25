// [temp.variadic]/5: a lambda in the pattern of a pack expansion calls a
// function template whose argument, a value over the pack, is the only trace
// of the pack. The function is instantiated while the lambda is rebuilt for
// the first element; the pack its argument was written with is not one the
// rebuilt lambda names, so the elements are expanded (WP-6382).
//   condition, statement        the call in a lambda's body
//   arguments                   the lambda's calls as function arguments
//   local_class                 the call in a member function of a local class
//   nested, generic             the call in a lambda in the lambda
//   rebuilt                     all of it in a generic lambda, rebuilt while
//                               its own pack is still unknown
//@ expect: run
//@ std: c++20
//@ requires: clang<22
//@ stdout: 12 6 66 12 12 14 18
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct B { long x; };
#define TRAIT __is_same(V<decltype(T::x)>, void)
#define SIZE (sizeof(V<decltype(T::x)> *) == sizeof(void *))
template <bool X> constexpr bool yes() { return X; }
int join(int a, int b) { return 10 * a + b; }
template <class... T> int condition() { return ([] { return yes<TRAIT>() ? 6 : 7; }() + ...); }
template <class... T> int statement() { return ([] { yes<SIZE>(); return 3; }() + ...); }
template <class... T> int arguments() { return join([] { return yes<SIZE>() ? 6 : 7; }()...); }
template <class... T> int local_class() {
  return ([] { struct L { int f() { return yes<TRAIT>() ? 6 : 7; } }; return L{}.f(); }() + ...);
}
template <class... T> int nested() { return ([] { return [] { return yes<TRAIT>() ? 6 : 7; }(); }() + ...); }
template <class... T> int generic() { return ([] { return [](auto z) { return (yes<SIZE>() ? 6 : 7) + z; }(1); }() + ...); }
template <class... Q> int rebuilt() {
  return []<class... T>(T *...) {
    return ([] { struct L { int f() { return yes<SIZE>() ? 6 : 7; } }; return L{}.f() + [] { yes<TRAIT>(); return 3; }(); }() + ...);
  }((Q *)0 ...);
}
int main() {
  printf("%d %d %d %d %d %d %d\n", condition<A, B>(), statement<A, B>(), arguments<A, B>(), local_class<A, B>(),
         nested<A, B>(), generic<A, B>(), rebuilt<A, B>());
}
