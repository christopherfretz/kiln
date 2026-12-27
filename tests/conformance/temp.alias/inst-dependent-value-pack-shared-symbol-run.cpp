// Clang takes the value of each alias argument before expanding the pack.
// At level 19 kiln keeps the expression, and the encoding of a string
// literal omits its text. Both calls use the first overload and print 11
// without a diagnostic. Clang 19 and 22 give the two overloads distinct names.
//@ expect: run
//@ xfail(kiln): two overloads share one symbol (WP-6382)
//@ requires: clang<22
//@ std: c++20
//@ stdout: 12
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
#define SIZE (sizeof(V<decltype(T::x)> *) == 8)

extern "C" int printf(const char *, ...);
template <class... T> struct O {
  template <class... U> static int g(Ct<(SIZE && "ab"[0] == 'a'), U, char>...) { return 1; }
  template <class... U> static int g(Ct<(SIZE && "ca"[0] == 'a'), U, char>...) { return 2; }
};
int main() { printf("%d\n", O<A>::g<long *>((long *)0) * 10 + O<A>::g<long *>('a')); }
