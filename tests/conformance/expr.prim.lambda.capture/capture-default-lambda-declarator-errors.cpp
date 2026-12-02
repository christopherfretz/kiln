// [expr.prim.lambda.capture]/3: non-local capture-defaults rejected by both
// clang 19 and clang 22 — namespace-scope lambda template-head requires-clause,
// init-capture, parameter default argument, function template trailing
// requires-clause, concept definition, and static member initializer (WP-3953).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 17:44 error "non-local lambda expression cannot have a capture-default"
//@ diag: 18:35 error "non-local lambda expression cannot have a capture-default"
//@ diag: 19:23 error "non-local lambda expression cannot have a capture-default"
//@ diag: 20:17 error "non-local lambda expression cannot have a capture-default"
//@ diag: 22:33 error "non-local lambda expression cannot have a capture-default"
//@ diag: 24:24 error "non-local lambda expression cannot have a capture-default"
//@ diag: 26:25 error "non-local lambda expression cannot have a capture-default"
//@ diag: 28:41 error "non-local lambda expression cannot have a capture-default"

auto h1 = []<class T> requires requires { [=] {}; } (T) {};
auto h2 = []<class T> requires (([=] { return true; })()) (T) {};
auto d1 = [](int a = [=] { return 1; }()) { return a; };
auto i1 = [a = [=] { return 1; }()]() { return a; };
template <class T>
void g1(T) requires requires { [=] {}; } {}
template <class T>
void g2(T) requires (([=] { return true; })()) {}
template <class T>
concept C = requires { [=] {}; };
struct S {
  static constexpr bool b = requires { [=] {}; };
};
