// [expr.prim.lambda.closure], [temp.constr.atomic]: enclosing local
// constants (static constexpr, non-static constexpr, const int, local
// enums, local class enums) named in a lambda's or local class member's
// requires-clause, inside non-template functions, function templates,
// generic lambdas, nested lambdas, and class template member functions
// (WP-3953).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags

void non_template_cases() {
  static constexpr int N = 3;
  constexpr int M = 3;
  static const int SC = 3;
  const int C = 3;
  auto l1 = []<class T>(T) requires (N > 0) {};
  auto l2 = []<class T>(T) requires (M > 0) {};
  auto l3 = []<class T>(T) requires (SC > 0 && C > 0) {};
  auto l4 = []<class T>(T) requires requires (T x) {
    requires N > 0;
    requires sizeof(T) <= N + 4;
    sizeof(int[N]);
  } {};
  auto outer = []() {
    auto inner = []<class T>(T) requires (N > 0) {};
    inner(1);
  };
  l1(1);
  l2(1);
  l3(1);
  l4(1);
  outer();
}

template <int K>
void template_fn_cases() {
  static constexpr int N = K;
  constexpr int M = K;
  static constexpr int arr[2] = {K, 2};
  enum { E = K };
  struct H {
    enum { HE = K };
  };

  auto l_trail = []<class T>(T) requires (N > 0) {};
  auto l_head = []<class T> requires (N > 0) (T) {};
  auto l_nonstatic = []<class T>(T) requires (M > 0) {};
  auto l_arr = []<class T>(T) requires (arr[0] > 0) {};
  auto l_enum = []<class T>(T) requires (E > 0 && H::HE > 0) {};
  auto l_nongeneric = []() requires (N > 0) {};
  auto l_req = []<class T>(T) requires requires (T x) {
    requires N > 0;
    sizeof(int[N]);
  } {};
  l_trail(1);
  l_head(1);
  l_nonstatic(1);
  l_arr(1);
  l_enum(1);
  l_nongeneric();
  l_req(1);

  void (*fp)(int) = l_trail;
  fp(1);

  auto outer = []() {
    auto inner = []<class T>(T) requires (N > 0) {};
    inner(1);
  };
  outer();

  auto generic_outer = [](auto x) {
    static constexpr int S = sizeof(x);
    auto inner = []<class T>(T) requires (N > 0 && S > 0) {};
    inner(1);
  };
  generic_outer(1);

  if (true) {
    static constexpr int B = K;
    auto lb = []<class T>(T) requires (B > 0) {};
    lb(1);
  }

  struct Local {
    void m() requires (N > 0) {}
  };
  Local().m();
}

template <class U>
void template_fn_nondep_local() {
  static constexpr int N = 3;
  constexpr int M = 3;
  auto l1 = []<class T>(T) requires (N > 0) {};
  auto l2 = []<class T>(T) requires (M > 0) {};
  l1(1);
  l2(1);
}

template <int K>
auto make_lambda() {
  static constexpr int N = K;
  return []<class T>(T) requires (N > 0) {};
}

template <int K>
auto make_lambda_nonstatic() {
  constexpr int N = K;
  return []<class T>(T) requires (N > 0) {};
}

template <int K>
struct Box {
  void m() {
    static constexpr int N = K;
    auto l = []<class T>(T) requires (N > 0) {};
    l(1);
  }
  void out_of_line();
};

template <int K>
void Box<K>::out_of_line() {
  static constexpr int N = K;
  auto l = []<class T>(T) requires (N > 0) {};
  l(1);
}

void generic_lambda_in_non_template() {
  auto outer = [](auto x) {
    static constexpr int N = sizeof(x);
    constexpr int M = sizeof(x);
    auto inner = []<class T>(T) requires (N > 0 && M > 0) {};
    inner(1);
  };
  outer(1);
}

void entry() {
  non_template_cases();
  template_fn_cases<3>();
  template_fn_nondep_local<int>();
  make_lambda<3>()(1);
  make_lambda_nonstatic<3>()(1);
  Box<3>().m();
  Box<3>().out_of_line();
  generic_lambda_in_non_template();
}
