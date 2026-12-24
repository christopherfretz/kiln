// [temp.over.link]/6: constraints that give a concept different constants,
// constants of different types, or a dependent argument written in another
// way declare different templates; equal constants written in different
// ways declare one in a template-head, as clang 19 and 22 and GCC 13 and 16
// have it (WP-6030).
//@ expect: run
//@ std: c++20
//@ stdout: 1 4 | 4 8 | 1 | 7 8 9 | 4 8 | 10 11 12 13 | 1 14 | 15 16 17 18 | 1 20 21
template <class T, int N> concept Size = sizeof(T) == N;
template <class T, auto N> concept Same = sizeof(T) == sizeof(N);

template <class T> requires Size<T, 1> int f(T) { return 1; }
template <class T> requires Size<T, 4> int f(T) { return 4; }

template <class T> requires Same<T, 1> int g(T) { return 4; }
template <class T> requires Same<T, 1LL> int g(T) { return 8; }

// `N + 1` and `1 + N` are not equivalent: two templates, both viable.
template <class T, int N> int *pick(T) requires Size<T, N + 1>;
template <class T, int N> int *pick(T) requires Size<T, 1 + N>;
template <class T> concept OnePick = requires(T t) { pick<T, 3>(t); };

// One template: its default argument and its definition belong together.
template <class T> requires Size<T, 5 - 1> int i(T, int = 7);
template <class T> requires Size<T, 4> int i(T, int n) { return n; }

// The same for the elements of a pack.
template <class T, int... N> concept Any = ((sizeof(T) == N) || ...);
template <class T> requires Any<T, 1, 5 - 1> int j(T, int = 8);
template <class T> requires Any<T, 1, 4> int j(T, int n) { return n; }
template <Any<1, 5 - 1> T> int k(T, int = 9);
template <Any<1, 4> T> int k(T, int n) { return n; }

// The type of the parameter, or of the elements of its pack, is an argument
// before it.
int x, y;
template <class T, class U, U N> concept Of = sizeof(T) == sizeof(U);
template <class T, class U, U... N> concept AllOf = sizeof(T) == sizeof(U) && sizeof...(N) == 2;
template <class T> requires Of<T, int, 1> int l(T) { return 4; }
template <class T> requires Of<T, long long, 1> int l(T) { return 8; }
template <class T> requires Of<T, const int *, &x> int m(T, int = 10);
template <class T> requires Of<T, const int *, &(x)> int m(T, int n) { return n; }
template <class T> requires AllOf<T, int, 1, 5 - 1> int n(T, int = 11);
template <class T> requires AllOf<T, int, 1, 4> int n(T, int n) { return n; }
template <AllOf<int, 1, 5 - 1> T> int o(T, int = 12);
template <AllOf<int, 1, 4> T> int o(T, int n) { return n; }
template <class T> requires AllOf<T, const int *, &x, &y> int p(T) { return 0; }
template <class T> requires AllOf<T, const int *, &(x), &y> && true int p(T) { return 13; }

// Placeholder types compare by the expression as it is written: two
// templates in clang 19 and 22 (GCC has one), and one for the same
// expression.
template <class T> Size<4> auto two(T) { return 4; }
template <class T> Size<5 - 1> auto two(T) { return 4; }
template <class T> concept OneTwo = requires(T t) { two(t); };
template <class T> Size<5 - 1> auto one(T, int = 14);
template <class T> Size<5 - 1> auto one(T, int n) { return n; }

// The placeholder type of a template parameter is `auto` there, and its
// type-constraint is one of the head's: `4` and `5 - 1` are one template.
template <Size<4> auto V> int q(int = 15);
template <Size<5 - 1> auto V> int q(int n) { return n; }
template <Size<4> auto V> struct W;
template <Size<5 - 1> auto V> struct W { int m(); };
template <Size<4> auto V> int W<V>::m() { return 16; }
template <Size<4> auto V> int r() { return 17; }
template <Size<1> auto V> int r() { return 18; }

// Two placeholders without a constraint are two templates too.
template <auto V> int s() { return 1; }
template <decltype(auto) V> int s() { return 2; }
template <int V> concept OneS = requires { s<V>(); };

// Constraints are compared by the converted constant: `N + 1` with `0` for
// `N` is the atomic constraint of `1` ([temp.constr.atomic]/2), so the
// second and the fourth are more constrained.
template <class T, int N> concept AtLeast = sizeof(T) >= N;
template <class T, int N> concept After = AtLeast<T, N + 1>;
template <class T> requires After<T, 0> int t(T) { return 19; }
template <class T> requires AtLeast<T, 1> && true int t(T) { return 20; }
template <After<0> T> int u(T) { return 20; }
template <AtLeast<1> T> requires true int u(T) { return 21; }

extern "C" int printf(const char *, ...);
int main() {
  printf("%d %d | %d %d | %d | %d %d %d | %d %d | %d %d %d %d | %d %d | %d %d %d %d | %d %d %d\n", f('a'), f(0), g(0), g(0LL),
         !OnePick<int>, i(0), j(0), k(0), l(0), l(0LL), m(&x), n(0), o(0), p(&x), !OneTwo<int>, one(0),
         q<1>(), W<1>().m(), r<1>(), r<'a'>(), !OneS<1>, t(0), u(0));
}
