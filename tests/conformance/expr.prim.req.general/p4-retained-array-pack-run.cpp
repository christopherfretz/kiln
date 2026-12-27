// [expr.prim.req.general]/4, [dcl.fct]/5: a pack of arrays that is still a pack
// after the first substitution, in a generic lambda of a function template
// (WP-6276). It keeps the array type, which the second substitution checks, and
// is a pack of pointers already. GCC agrees. clang agrees on `invalid`, but
// rejects `++t` in `adjusted` with "cannot increment value of type 'T[3]'".
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19/22 reject `++t` on a pack of arrays in a generic lambda
template <class U> constexpr bool invalid() {
  auto l = []<class... T>() { return requires(U u, T (...t)[]) { 1; }; };
  return l.template operator()<int, void>();
}
template <class U> constexpr bool adjusted() {
  auto l = []<class... T>() { return requires(U u, T (...t)[3]) { (++t, ...); }; };
  return l.template operator()<int, char>();
}
static_assert(!invalid<int>());
static_assert(adjusted<int>());
int main() { return invalid<int>() + !adjusted<int>(); }
