// [temp.friend]/9: a friend template whose constraint names a parameter of
// the enclosing class template "does not declare the same function template
// as a declaration in any other scope", whichever of the two comes first: a
// namespace-scope template with an equal head after the instantiation of the
// class is another template, for each way to write the constraint and for a
// type argument as for a constant. clang 19 and 22 agree (WP-6030).
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 | 1 2 | 1 2 | 1 2 | 1 2 | 1 2 | 11111111 | 3 4 | 5 6
template <class T, int N> concept S = sizeof(T) >= N;
template <class T, class U> concept Same = sizeof(T) == sizeof(U);

template <int N, class U> struct A {
  template <S<N> T> friend int head(T, A) { return 1; }
  template <class T> requires S<T, N> friend int clause(T, A) { return 1; }
  template <class T> friend int trailing(T, A) requires S<T, N> { return 1; }
  friend int abbreviated(S<N> auto, A) { return 1; }
  template <S<N> T> friend int operator+(A, T) { return 1; }
  template <Same<U> T> friend int type(T, A) { return 1; }
  // Not of the enclosing template's parameters: the namespace's templates.
  template <S<1> T> friend int same(T, A);
  template <Same<int> T> friend int same_type(T, A);
};
using X = A<1, int>;
X a;

// The friends alone.
int friends[] = {head(0, a), clause(0, a), trailing(0, a), abbreviated(0, a), a + 0, type(0, a)};

template <S<1> T> int head(T, X) { return 2; }
template <class T> requires S<T, 1> int clause(T, X) { return 2; }
template <class T> int trailing(T, X) requires S<T, 1> { return 2; }
int abbreviated(S<1> auto, X) { return 2; }
template <S<1> T> int operator+(X, T) { return 2; }
template <Same<int> T> int type(T, X) { return 2; }
template <S<1> T> int same(T, X) { return 3; }
template <Same<int> T> int same_type(T, X) { return 4; }

// Both are candidates now, and neither is better.
template <class T> constexpr bool two_heads = !requires(T t) { head(t, a); };
template <class T> constexpr bool two_clauses = !requires(T t) { clause(t, a); };
template <class T> constexpr bool two_trailing = !requires(T t) { trailing(t, a); };
template <class T> constexpr bool two_abbreviated = !requires(T t) { abbreviated(t, a); };
template <class T> constexpr bool two_operators = !requires(T t) { a + t; };
template <class T> constexpr bool two_types = !requires(T t) { type(t, a); };

// Two specializations: a template each, and one that comes after the
// namespace's, with an equal head too.
template <int N> struct B {
  template <S<N> T> friend int each(T, B) { return 4 + N; }
  template <S<N> T> friend int late(T, B) { return 4 + N; }
};
B<1> b1;
B<2> b2;
template <S<1> T> int late(T, B<1>);
template <class T, int N> constexpr bool two_late = !requires(T t, B<N> b) { late(t, b); };

extern "C" int printf(const char *, ...);
int main() {
  printf("%d %d | %d %d | %d %d | %d %d | %d %d | %d %d", friends[0], ::head(0, a), friends[1],
         ::clause(0, a), friends[2], ::trailing(0, a), friends[3], ::abbreviated(0, a), friends[4],
         ::operator+(a, 0), friends[5], ::type(0, a));
  printf(" | %d%d%d%d%d%d%d%d", two_heads<int>, two_clauses<int>, two_trailing<int>,
         two_abbreviated<int>, two_operators<int>, two_types<int>, two_late<int, 1>,
         !two_late<int, 2>);
  printf(" | %d %d | %d %d\n", same(0, a), same_type(0, a), each(0, b1), each(0, b2));
}
