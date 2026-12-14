// [temp.inst]/13, [temp.decls.general]/3, [temp.deduct.general]:
// Non-generic lambda contracts instantiate with the call operator declaration.
// Their predicate failures are outside the requirement's immediate context.
//@ expect: compile-fail
//@ std: c++26
//@ skip(clang): clang 22 does not implement P2900 contracts
//@ diag: 27:29 error "use of undeclared identifier 'pre_ok'"
//@ diag: 30:38 error "use of undeclared identifier 'post_ok'"

namespace allowed {
struct Value { using param = int; };
bool pre_ok(Value);
bool post_ok(Value, int);
}
struct Missing {};

template<class T> concept Parameter = requires {
  [](typename T::param) { return 0; };
};
template<class T> concept ReturnType = requires (T t) {
  [](T x) -> decltype(pre_ok(x)) { return true; }(t);
};
static_assert(Parameter<allowed::Value> && ReturnType<allowed::Value>);
static_assert(!Parameter<Missing> && !ReturnType<Missing>);

template<class T> concept WithPre = requires (const T& t) {
  [](const T& x) -> int pre(pre_ok(x)) { return 0; }(t);
};
template<class T> concept WithPost = requires (const T& t) {
  [](const T& x) -> int post(result: post_ok(x, result)) { return 0; }(t);
};
static_assert(WithPre<allowed::Value> && WithPost<allowed::Value>);
static_assert(!WithPre<Missing>);
static_assert(!WithPost<Missing>);
