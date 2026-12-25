// [temp.variadic]/5, [temp.constr.atomic]/3: a lambda is the pattern of an
// expansion over X, the outer generic lambda's parameter pack: each closure's
// constraint reads its own element. X is int, char: with N 4 the first
// constraint is true and the second false (sizes 1 + 4), with N 9 both are
// false (4 + 4); constraints left unchecked give 1 + 1 (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 crash on this program
//@ skip(gcc): g++ 13, 14 and 16 do not find the pack in the constraint, or crash
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class... A> constexpr int sum(A... a) { return (a + ... + 0); }
template <bool B> struct Bool {
  static constexpr bool value = B;
};

template <class T, int N, int K> bool in_noexcept() {
  return noexcept([]<class... X>(X...) noexcept(Bool<(sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}(X())) + ...) == K>::value) {}(T(), 'a'));
}
template <class T, int N, int K> bool in_return_type() {
  return sizeof(*[]<class... X>(X...) -> char (*)[(sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}(X())) + ...)] { return nullptr; }(T(), 'a')) == K;
}
template <class T, int N> int in_body() {
  return []<class... X>(X...) { return (int)(sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}(X())) + ...); }(T(), 'a');
}
template <class T, int N> int in_arguments() {
  return []<class... X>(X...) { return sum((int)sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}(X()))...); }(T(), 'a');
}
// T is named too, at its own level.
template <class T, int N> int both_levels() {
  return []<class... X>(X...) { return (int)(sizeof(Over{[]<class Q>(Q) requires (sizeof(X) + sizeof(T) == N + 4) { return 'a'; }, [](...) { return 1; }}(X())) + ...); }(T(), 'a');
}
// The constraint names the pack of function parameters.
template <class T, int N> int in_body_parameter() {
  return []<class... X>(X... x) { return (int)(sizeof(Over{[]<class Q>(Q) requires (sizeof(x) == N) { return 'a'; }, [](...) { return 1; }}(X())) + ...); }(T(), 'a');
}
template <int N, class... X> int parameter(X... x) {
  return (int)(sizeof(Over{[]<class Q>(Q) requires (sizeof(x) == N) { return 'a'; }, [](...) { return 1; }}(X())) + ...);
}
// In a default template argument of a lambda in the body.
template <class T, int N> int in_default() {
  return []<class... X>(X...) { return []<int D = (int)(sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}(X())) + ...)>() { return D; }(); }(T(), 'a');
}
// The inner lambda is not generic.
template <class T, int N> int plain() {
  return []<class... X>(X...) { return (int)(sizeof(Over{[](X) requires (sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}(X())) + ...); }(T(), 'a');
}

int main() {
  if (!in_noexcept<int, 4, 5>() || in_noexcept<int, 4, 2>() || !in_noexcept<int, 9, 8>()) return 1;
  if (!in_return_type<int, 4, 5>() || !in_return_type<int, 9, 8>()) return 2;
  if (in_body<int, 4>() != 5 || in_body<int, 9>() != 8) return 3;
  if (in_arguments<int, 4>() != 5 || in_arguments<int, 9>() != 8) return 4;
  if (both_levels<int, 4>() != 5 || both_levels<int, 9>() != 8) return 5;
  if (plain<int, 4>() != 5 || plain<int, 9>() != 8) return 6;
  if (in_body_parameter<int, 4>() != 5 || in_body_parameter<int, 9>() != 8) return 7;
  if (parameter<4>(1, 'a') != 5 || parameter<1>(1, 'a') != 5 || parameter<9>(1, 'a') != 8) return 8;
  if (in_default<int, 4>() != 5 || in_default<int, 9>() != 8) return 9;
  return 0;
}
