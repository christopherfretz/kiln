// [expr.prim.lambda.capture]/3: a capture-default in a lambda's post-parameter
// declarator clauses (noexcept, trailing return type, trailing requires-clause)
// is in the call operator's function context even for a namespace-scope lambda,
// and in a requires-expression when 'this' is capturable (both clang 19 and
// clang 22 accept; WP-3953).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags

auto ns_trail_req = []<class T>(T) requires (([=] { return true; })()) {};
auto ns_trail_ret = []<class T>(T) -> decltype([=] { return 1; }()) { return 1; };
auto ns_noexcept = []() noexcept(([=] { return true; })()) {};
auto ns_trail_ref = []<class T>(T) requires (([&] { return true; })()) {};

void local_fn() {
  auto l1 = []<class T>(T) requires (([=] { return true; })()) {};
  auto l2 = []<class T> requires (([=] { return true; })()) (T) {};
  l1(1);
  l2(1);
}

struct S {
  int x = 1;
  bool dmi_req = requires { [=] {}; };
  int dmi_this = [this]<class T>(T) requires requires { [=] {}; } { return 1; }(1);
  void mf() {
    bool b = requires { [=] {}; };
    auto l1 = [this]<class T>(T) requires requires { [=] {}; } {};
    auto l2 = [this]<class T> requires requires { [=] {}; } (T) {};
    auto l3 = [=]<class T>(T) requires requires { [=] {}; } {};
    auto l4 = [=]<class T> requires requires { [=] {}; } (T) {};
    auto l5 = []<class T>(T) requires (([=] { return true; })()) {};
    auto l6 = []<class T> requires (([=] { return true; })()) (T) {};
    l1(1);
    l2(1);
    l3(1);
    l4(1);
    l5(1);
    l6(1);
    (void)b;
  }
  template <class T>
  void tm(T) requires requires { [=] {}; } {}
};

void use() {
  ns_trail_req(1);
  ns_trail_ret(1);
  ns_noexcept();
  ns_trail_ref(1);
  local_fn();
  S s;
  s.mf();
  s.tm(1);
}
