// [temp.dep.expr], [temp.type]/4: `sizeof(Q)` is not type-dependent, so
// `M<decltype(sizeof(Q))>` is a known class and its member class template is
// a type without `typename`. clang 19, clang 22 and GCC refuse it (a row in
// docs/status/deviations.md). An operand that is type-dependent makes the
// class an unknown specialization.
//@ std: c++20
//@ expect: run
//@ skip(clang): takes every decltype that names a template parameter for a dependent type
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class> using Always = Y;
template <class T> T val();
template <class T> concept True = true;
template <class T> using Size = decltype(sizeof(T));
template <class T> using Type = decltype(T{});
template <class O> struct M { template <class T> requires(sizeof(O) != 2) struct G { G(T) {} }; };
#define PICK(name, ...)                                                                    \
  template <class Q> auto name(int) -> decltype(__VA_ARGS__, 1) { return 1; }              \
  template <class Q> int name(...) { return 2; }
PICK(size, M<decltype(sizeof(Q))>::G(Z{}))
PICK(alignment, M<decltype(alignof(Q))>::G(Z{}))
PICK(no_throw, M<decltype(noexcept(Q{}))>::G(Z{}))
PICK(cast, M<decltype(static_cast<int>(sizeof(Q)))>::G(Z{}))
PICK(concept_id, M<decltype(True<Q>)>::G(Z{}))
PICK(known, M<decltype(val<Always<Q>>())>::G(Z{}))
PICK(size_alias, M<Size<Q>>::G(Z{}))
PICK(type_alias, M<Type<Q>>::G(Z{}))
PICK(value, M<decltype(Q{})>::G(Z{}))
PICK(parentheses, M<decltype((Q{}))>::G(Z{}))
PICK(comma, M<decltype(Q{}, 1)>::G(Z{}))
int main() {
  if (size<Y>(0) != 1 || alignment<Y>(0) != 1 || no_throw<Y>(0) != 1) return 1;
  if (cast<Y>(0) != 1 || concept_id<Y>(0) != 1 || known<Y>(0) != 1 || size_alias<Y>(0) != 1) return 2;
  if (value<Y>(0) != 2 || type_alias<Y>(0) != 2 || parentheses<Y>(0) != 2 || comma<Y>(0) != 2) return 3;
  return 0;
}
