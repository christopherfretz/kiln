// [temp.dep.type]/6: `M<decltype(sizeof(Q))>::G(x)` without `typename`,
// where the operand of `decltype` is not type-dependent, and a member class
// template `G` with a constraint: the name is not taken for a type, also
// where a specialization of the class has no `G` that fits. The same for a
// constraint in a partial specialization only, declared before or after the
// use, and for an operand that is type-dependent.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class T> concept True = true;
template <class T> using Size = decltype(sizeof(T));
template <class T> using Type = decltype(T{});
#define MEMBER template <class T> requires(sizeof(O) != 2) struct G { G(T) {} };
template <class O> struct M { MEMBER };
template <class O> struct NoG { MEMBER };
template <> struct NoG<decltype(sizeof(0))> {};
template <class O> struct FalseG { MEMBER };
template <> struct FalseG<decltype(sizeof(0))> {
  template <class T> requires(sizeof(T) == 99) struct G { G(T) {} };
};
template <class O> struct Before { template <class T> struct G { G(T) {} }; };
template <class O> struct Before<O *> { MEMBER };
template <class O> struct After { template <class T> struct G { G(T) {} }; };
#define PICK(name, ...)                                                                    \
  template <class Q> auto name(int) -> decltype(__VA_ARGS__, 1) { return 1; }              \
  template <class Q> int name(...) { return 2; }
PICK(size, M<decltype(sizeof(Q))>::G(Z{}))
PICK(alignment, M<decltype(alignof(Q))>::G(Z{}))
PICK(no_throw, M<decltype(noexcept(Q{}))>::G(Z{}))
PICK(cast, M<decltype(static_cast<int>(sizeof(Q)))>::G(Z{}))
PICK(concept_id, M<decltype(True<Q>)>::G(Z{}))
PICK(size_alias, M<Size<Q>>::G(Z{}))
PICK(type_alias, M<Type<Q>>::G(Z{}))
PICK(value, M<decltype(Q{})>::G(Z{}))
PICK(parentheses, M<decltype((Q{}))>::G(Z{}))
PICK(comma, M<decltype(Q{}, 1)>::G(Z{}))
PICK(no_g, NoG<decltype(sizeof(Q))>::G(Z{}))
PICK(false_g, FalseG<decltype(sizeof(Q))>::G(Z{}))
PICK(before, Before<decltype(sizeof(Q))>::G(Z{}))
PICK(after, After<decltype(sizeof(Q))>::G(Z{}))
template <class O> struct After<O *> { MEMBER };
int main() {
  if (size<Y>(0) != 2 || alignment<Y>(0) != 2 || no_throw<Y>(0) != 2) return 1;
  if (cast<Y>(0) != 2 || concept_id<Y>(0) != 2 || size_alias<Y>(0) != 2) return 2;
  if (value<Y>(0) != 2 || type_alias<Y>(0) != 2 || parentheses<Y>(0) != 2 || comma<Y>(0) != 2) return 3;
  if (no_g<Y>(0) != 2 || false_g<Y>(0) != 2) return 4;
  if (before<Y *>(0) != 2 || after<Y *>(0) != 2) return 5;
  return 0;
}
