// [dcl.contract.func], [temp.inst], [expr.prim.lambda.closure]:
// rebuilding a lambda also substitutes its call operator's precondition.
//@ expect: compile-fail
//@ std: c++26
//@ skip(clang): clang 22 does not implement P2900 contracts
//@ diag: 10:29 error "use of undeclared identifier 'nope'"

struct X {};
template<class T> int fn(T t) {
  auto lambda = [](T u) pre(nope(u)) { return 0; };
  return lambda(t);
}
int result = fn(X{});
