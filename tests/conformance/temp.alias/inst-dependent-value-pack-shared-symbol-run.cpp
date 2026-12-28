// Itanium C++ ABI §5.1.5. Clang encodes the values true and false.
// Kiln omits the string contents from the expression encoding, so the
// first overload runs twice without a diagnostic in each pair. Before
// WP-5845 kiln at level 19 rejected the plain calls as ambiguous.
//@ expect: run
//@ xfail(kiln): two overloads share one symbol (WP-6382)
//@ std: c++20
//@ stdout: 12 12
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

constexpr bool first(const char *s) { return s[0] == 'a'; }
template <class... T> int g(Ct<(SIZE && first("ab")), long *, char>...) { return 1; }
template <class... T> int g(Ct<(SIZE && first("ca")), long *, char>...) { return 2; }

int main() {
  printf("%d %d\n", O<A>::g<long *>((long *)0) * 10 + O<A>::g<long *>('a'),
         g<A>((long *)0) * 10 + g<A>('a'));
}
