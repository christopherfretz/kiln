// [temp.constr.atomic]/3, [over.match.viable]/3: a lambda in the declarator of
// a generic lambda, itself in the body of a generic lambda in a template. Its
// constraint is false, so the call is ill-formed at every compatibility level:
// a constraint that could not be checked must not count as satisfied (WP-5697).
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang 22 accepts the call
template <class T> int f() {
  return [](auto w) { return (int)sizeof([]<class X>(X) -> decltype([](X) requires (sizeof(X) == 9) { return 'a'; }(X())) { return 'b'; }(w)); }(T());
}
int main() { return f<int>(); }
