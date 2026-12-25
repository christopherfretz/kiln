// [temp.res.general]/4: the declaration of a variable template is a
// simple-declaration at namespace scope, where `P<Q>::In::R` names a type
// without `typename`. It is the member of the explicit specialization's `In`
// (141), not the primary template's (81), nor `P<Y>::R` (101), each with a
// value of its own here.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 and 22 crash in code generation; GCC 16.1 has 81 for `plain`, 141 for the others
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class O> struct P {
  template <class T> requires(sizeof(O) >= 1) struct R { int v = 21; R(T) {} };
  struct In { template <class T> requires(sizeof(O) >= 1) struct R { int v = 81; R(T) {} }; };
};
template <> struct P<Y> {
  template <class T> requires(sizeof(Y) >= 1) struct R { int v = 101; R(T) {} };
  struct In { template <class T> requires(sizeof(Y) >= 1) struct R { int v = 141; R(T) {} }; };
};
template <class Q> P<Q>::In::R plain = Z{};
template <class Q> const P<Q>::In::R constant = Z{};
template <class Q> typename P<Q>::In::template R<Z> written = Z{};
P<Y>::In::R known = Z{};
template <class Q> struct Member { static inline P<Q>::In::R r = Z{}; };
static_assert(__is_same(decltype(plain<Y>), decltype(known)));
static_assert(__is_same(decltype(Member<Y>::r), decltype(known)));
int main() {
  if (plain<Y>.v != 141 || constant<Y>.v != 141 || written<Y>.v != 141) return 1;
  return known.v == 141 && Member<Y>::r.v == 141 && plain<Z>.v == 81 ? 0 : 2;
}
