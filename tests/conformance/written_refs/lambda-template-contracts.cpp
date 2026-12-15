// [dcl.contract.func], [dcl.contract.res], [temp.inst]: the predicates
// retain their written names and get substitution rows for the rebuilt
// call operator, including the specialization of a generic lambda.
//@ expect: compile-ok
//@ std: c++26
//@ skip(clang): clang 22 does not implement P2900 contracts
//@ written-refs: lambda-template-contracts.refs
struct Value {
  constexpr bool before() const { return true; }
  constexpr bool after() const { return true; }
};
template<class T> auto typed(T t) {
  return [](T u) pre(u.before()) post(r: r.after()) { return u; }(t);
}
template<class T> auto generic(T t) {
  return []<class U>(U u) pre(u.before()) post(r: r.after()) { return u; }(t);
}
Value a = typed(Value{});
Value b = generic(Value{});
