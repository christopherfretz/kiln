// [dcl.contract.res], [temp.inst]: an instantiated generic lambda in a member
// must check its postcondition using the call operator's deduced result.
//@ expect: compile-fail
//@ std: c++26
//@ args: -fcontract-evaluation-semantic=enforce
//@ skip(clang): clang 22 does not implement P2900 contracts
//@ diag: 12:56 error "use of undeclared identifier 'nope'"

struct X { int value; };
template<class T> struct Owner {
  int call(T t) {
    auto lambda = []<class U>(const U u) post(result: nope(T{result})) {
      return u.value;
    };
    return lambda(t);
  }
};
int result = Owner<X>{}.call(X{1});
