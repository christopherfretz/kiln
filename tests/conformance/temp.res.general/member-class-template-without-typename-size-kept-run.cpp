// [temp.dep.type]: after a qualifier that waits only for a `decltype` whose
// operand is not type-dependent, a member class template is still taken for
// a type without `typename` where its arguments are written out, also with a
// constraint, and where it has no constraint, also with a type made from the
// `decltype`. clang 19 and clang 22 take the fallback in all (WP-6539).
//@ std: c++20
//@ expect: run
//@ skip(clang): pins an answer that is to change (WP-6539)
struct Z { char c[2]; };
template <class O> struct M {
  template <class T> struct U { U(T) {} };
  template <class T> requires(sizeof(O) == 8) struct G { G(T) {} };
};
#define PICK(name, ...)                                                                    \
  template <class Q> auto name(int) -> decltype(__VA_ARGS__, 1) { return 1; }              \
  template <class Q> int name(...) { return 2; }
PICK(written, M<decltype(sizeof(Q))>::G<Z>(Z{}))
PICK(pointer, M<decltype(sizeof(Q)) *>::U(Z{}))
PICK(lvalue_ref, M<decltype(sizeof(Q)) &>::U(Z{}))
PICK(rvalue_ref, M<decltype(sizeof(Q)) &&>::U(Z{}))
PICK(member_pointer, M<decltype(sizeof(Q)) Z::*>::U(Z{}))
PICK(unknown_bound, M<decltype(sizeof(Q))[]>::U(Z{}))
PICK(array, M<decltype(sizeof(Q))[3]>::U(Z{}))
PICK(function, M<decltype(sizeof(Q))(int)>::U(Z{}))
int main() {
  if (written<Z>(0) != 1) return 1;
  if (pointer<Z>(0) != 1 || lvalue_ref<Z>(0) != 1 || rvalue_ref<Z>(0) != 1) return 2;
  if (member_pointer<Z>(0) != 1 || unknown_bound<Z>(0) != 1 || array<Z>(0) != 1) return 3;
  return function<Z>(0) == 1 ? 0 : 4;
}
