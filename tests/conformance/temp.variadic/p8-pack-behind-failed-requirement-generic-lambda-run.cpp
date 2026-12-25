// [expr.prim.req.general]/5, [temp.variadic]/8: a fold in a generic lambda whose
// pattern names only a pack of the enclosing template, behind a requirement
// that fails. One term for each element (WP-6494).
//@ expect: run
//@ std: c++20
//@ stdout: 2 0 2 1
//@ skip(gcc): g++ 16.1 rejects it, "parameter packs not expanded with '...'"
extern "C" int printf(const char *, ...);
template <class T> concept No = sizeof(T) == 99;
struct X {};
struct Z {};
template <class T, class... Ts> constexpr int count() {
  return [](auto) { return (0 + ... + int(!requires { requires No<T>; sizeof(Ts); })); }(1);
}
template <class T, class... Ts> constexpr int inner() {
  return [](auto v) {
    return []<class... Us>(Us...) { return (0 + ... + int(!requires { requires No<T>; sizeof(Ts); })); }(v, v, v);
  }(1);
}
template <class T, class... Ts> constexpr bool all() {
  return [](auto) { return (!requires { requires No<T>; sizeof(Ts); } && ...); }(1);
}
static_assert(count<X, Z, Z>() == 2 && count<X>() == 0);
template <int N> int value() { return N; }
int main() { printf("%d %d %d %d\n", value<count<X, Z, Z>()>(), value<count<X>()>(), value<inner<X, Z, Z>()>(), value<all<X, Z>()>()); }
