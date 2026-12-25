// [temp.res.general]/4: member class templates of an unknown specialization
// that kiln takes for a type although `typename` is missing (WP-6433): the
// parser decides from the tokens and does not see through an alias
// template-id, a dependent base of the own class or an argument that is
// more than a template parameter. Every `== 1` below is to be `== 2`, as in
// clang 19, clang 22 and GCC, but for the form with braces and the
// declarations, which are errors there.
//@ std: c++20
//@ expect: run
//@ skip(clang): pins kiln's answers that are to change (WP-6433)
struct Y { char c[1]; using t = Y; };
struct Z { char c[2]; };
template <class O> struct M {
  template <class T> requires(sizeof(O) == 1) struct R { R(T) {} };
  template <class T> requires(sizeof(O) == 1 && sizeof(T) == 2) struct B { B(T) {} };
  template <class T> requires(sizeof(O) == 1) struct AG { T t; };
};
template <class T> using MA = M<T>;
template <class T> using MAA = MA<T>;
struct W { template <class T> using MM = M<T>; };
#define PICK(name, ...)                                                                    \
  template <class Q> auto name(int) -> decltype(__VA_ARGS__, 1) { return 1; }              \
  template <class Q> int name(...) { return 2; }
PICK(alias, MA<Q>::R(Z{}))
PICK(both, MA<Q>::B(Z{}))
PICK(aggregate, MA<Q>::AG{Z{}})
PICK(alias_of_alias, MAA<Q>::R(Z{}))
PICK(member_alias, W::MM<Q>::R(Z{}))
PICK(member_type, M<typename Q::t>::R(Z{}))
PICK(type_of, M<decltype(Q{})>::R(Z{}))
template <class Q> requires requires { MA<Q>::R(Z{}); } int clause(int) { return 1; }
template <class Q> int clause(...) { return 2; }
template <class Q> concept C = requires { MA<Q>::R(Z{}); };
template <class O> struct D : M<O> {
  int h() {
    if constexpr (requires { D<O>::R(Z{}); }) return 1; else return 2;
  }
  template <class U> static auto g(int) -> decltype(U{}, D<O>::R(Z{}), 1) { return 1; }
  template <class U> static int g(...) { return 2; }
};
template <class Q> int declaration() {
  M<Q>::R r(Z{});
  M<Q>::AG a{Z{}};
  return sizeof(a) == 2 ? 1 : 2;
}
int main() {
  if (alias<Y>(0) != 1 || both<Y>(0) != 1 || aggregate<Y>(0) != 1) return 1;
  if (alias_of_alias<Y>(0) != 1 || member_alias<Y>(0) != 1) return 2;
  if (member_type<Y>(0) != 1 || type_of<Y>(0) != 1) return 3;
  if (clause<Y>(0) != 1 || !C<Y>) return 4;
  if (D<Y>().h() != 1 || D<Y>::g<Y>(0) != 1) return 5;
  if (declaration<Y>() != 1) return 6;
  return 0;
}
