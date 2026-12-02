// [stmt.expand], [temp.constr.atomic]: deferred constraints on lambdas and
// local-class members inside `template for` naming the expansion variable `I`
// or an iteration local `K`, in both template functions (WP-3975) and
// non-template functions (WP-3981), with calls and satisfied/unsatisfied
// checks in every iteration verified at both compile time and run time.
//@ expect: run
//@ std: c++26
//@ skip(clang): clang 22 does not implement expansion statements

template <int N> concept Pos = N > 0;
template <int N> concept Big = N >= 2;
template <int N> struct Box { int arr[N]; static constexpr int v = N; };
struct Pair { int a; int b; };

// --- WP-3975: inside templates ---

template <class T>
constexpr int tmpl_generic_I() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    r += [](auto) -> int requires (I == 1 || I == 2) { return I; }(0);
  }
  return r;
}

template <class T>
constexpr int tmpl_sizeof_I() {
  int r = 0;
  template for (constexpr int I : {4, 1}) {
    auto g = [](auto v) requires (sizeof(v) == I) { return 1; };
    r = r * 10 + (requires { g(0); } ? 1 : 0) + (requires { g('c'); } ? 2 : 0);
  }
  return r;
}

template <class T>
constexpr int tmpl_nongeneric_I() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    auto g1 = []() requires (I == 1) { return I; };
    auto g2 = []() requires (I == 2) { return I * 10; };
    if constexpr (requires { g1(); }) r += g1();
    if constexpr (requires { g2(); }) r += g2();
  }
  return r;
}

template <class T>
constexpr int tmpl_local_class_I() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    struct LC {
      constexpr int a(int) requires (I == 1) { return I; }
      constexpr int b(int) requires (I == 2) { return K; }
      constexpr int c(int) requires (I == 1 || I == 2) { return I + K; }
    };
    r += LC{}.c(0);
    if constexpr (requires { LC{}.a(0); }) r += LC{}.a(0);
    if constexpr (requires { LC{}.b(0); }) r += LC{}.b(0);
  }
  return r;
}

template <class T>
constexpr int tmpl_nested_expand() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    template for (constexpr int J : {10, 20}) {
      auto g = [](auto) requires (I + J == 11 || I + J == 22) { return I + J; };
      if constexpr (requires { g(0); }) r += g(0);
    }
  }
  return r;
}

template <class T>
constexpr int tmpl_decltype_concept_nttp() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    auto g = [](auto v) -> int
        requires (Pos<I> && Big<I> && sizeof(Box<I>) == I * sizeof(int) &&
                  sizeof(decltype(I)) == sizeof(int) && sizeof(v) == 4) {
      return Box<I>::v;
    };
    if constexpr (requires { g(0); }) r += g(0);
  }
  return r;
}

template <int... Is>
constexpr int tmpl_pack_I() {
  int r = 0;
  template for (constexpr int I : {Is...}) {
    auto g = [](auto v) requires (sizeof(v) == I) { return 1; };
    r = r * 10 + (requires { g(0); } ? 1 : 0) + (requires { g('c'); } ? 2 : 0);
  }
  return r;
}

template <class T>
constexpr int tmpl_destructuring_and_iterating() {
  constexpr Pair p{4, 1};
  constexpr int arr[2] = {4, 1};
  int r1 = 0, r2 = 0;
  template for (constexpr int I : p) {
    auto g = [](auto v) requires (sizeof(v) == I) { return 1; };
    r1 = r1 * 10 + (requires { g(0); } ? 1 : 0) + (requires { g('c'); } ? 2 : 0);
  }
  template for (constexpr int I : arr) {
    auto g = [](auto v) requires (sizeof(v) == I) { return 1; };
    r2 = r2 * 10 + (requires { g(0); } ? 1 : 0) + (requires { g('c'); } ? 2 : 0);
  }
  return r1 * 100 + r2;
}

template <class T>
constexpr int tmpl_nested_generic_lambda() {
  int r = 0;
  template for (constexpr int I : {4, 1}) {
    auto outer = [](auto) {
      return [](auto v) requires (sizeof(v) == I) { return 1; };
    };
    auto g = outer(0);
    r = r * 10 + (requires { g(0); } ? 1 : 0) + (requires { g('c'); } ? 2 : 0);
  }
  return r;
}

template <class T>
constexpr auto tmpl_return_lambda() {
  template for (constexpr int I : {1, 2}) {
    if constexpr (I == 2)
      return [](auto) -> int requires (I == 2) { return I; };
  }
}

// --- WP-3981: inside non-template functions ---

constexpr int nontempl_repro1_K() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I;
    r += [](auto) requires (K == 1 || K == 2) { return K; }(0);
  }
  return r;
}

constexpr int nontempl_repro2_sizeof_I() {
  int r = 0;
  template for (constexpr int I : {4, 1}) {
    auto g = [](auto v) requires (sizeof(v) == I) { return 1; };
    r = r * 10 + (requires { g(0); } ? 1 : 0) + (requires { g('c'); } ? 2 : 0);
  }
  return r;
}

constexpr int nontempl_local_class_K_I() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    struct LC {
      constexpr int a(int) requires (K == 10 || K == 20) { return K; }
      constexpr int b(int) requires (I == 1 || I == 2) { return I; }
      constexpr int c(int) requires (K == 10) { return 1; }
      constexpr int d(int) requires (I == 2) { return 2; }
    };
    r += LC{}.a(0) + LC{}.b(0);
    if constexpr (requires { LC{}.c(0); }) r += LC{}.c(0);
    if constexpr (requires { LC{}.d(0); }) r += LC{}.d(0);
  }
  return r;
}

constexpr int nontempl_nested_expand() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    template for (constexpr int J : {10, 20}) {
      auto g = [](auto) requires (I + J == 11 || I + J == 22) { return I + J; };
      if constexpr (requires { g(0); }) r += g(0);
    }
  }
  return r;
}

constexpr int nontempl_nested_generic_lambda() {
  int r = 0;
  template for (constexpr int I : {4, 1}) {
    auto outer = [](auto) {
      return [](auto v) requires (sizeof(v) == I) { return 1; };
    };
    auto g = outer(0);
    r = r * 10 + (requires { g(0); } ? 1 : 0) + (requires { g('c'); } ? 2 : 0);
  }
  return r;
}

constexpr int nontempl_lambda_conv_ptr() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    auto g = [](auto x) requires (K == 20) { return x + K; };
    if constexpr (requires { static_cast<int (*)(int)>(g); }) {
      int (*fp)(int) = g;
      r += fp(5);
    }
  }
  return r;
}

constexpr auto nontempl_return_lambda() {
  template for (constexpr int I : {1, 2}) {
    if constexpr (I == 2)
      return [](auto) -> int requires (I == 2) { return I; };
  }
}

static_assert(tmpl_generic_I<int>() == 3);
static_assert(tmpl_sizeof_I<int>() == 12);
static_assert(tmpl_nongeneric_I<int>() == 21);
static_assert(tmpl_local_class_I<int>() == 54);
static_assert(tmpl_nested_expand<int>() == 33);
static_assert(tmpl_decltype_concept_nttp<int>() == 2);
static_assert(tmpl_pack_I<4, 1>() == 12);
static_assert(tmpl_destructuring_and_iterating<int>() == 1212);
static_assert(tmpl_nested_generic_lambda<int>() == 12);
static_assert(tmpl_return_lambda<int>()(0) == 2);
static_assert(nontempl_repro1_K() == 3);
static_assert(nontempl_repro2_sizeof_I() == 12);
static_assert(nontempl_local_class_K_I() == 36);
static_assert(nontempl_nested_expand() == 33);
static_assert(nontempl_nested_generic_lambda() == 12);
static_assert(nontempl_lambda_conv_ptr() == 25);
static_assert(nontempl_return_lambda()(0) == 2);

int main() {
  if (tmpl_generic_I<int>() != 3) return 1;
  if (tmpl_sizeof_I<int>() != 12) return 2;
  if (tmpl_nongeneric_I<int>() != 21) return 3;
  if (tmpl_local_class_I<int>() != 54) return 4;
  if (tmpl_nested_expand<int>() != 33) return 5;
  if (tmpl_decltype_concept_nttp<int>() != 2) return 6;
  if (tmpl_pack_I<4, 1>() != 12) return 7;
  if (tmpl_destructuring_and_iterating<int>() != 1212) return 8;
  if (tmpl_nested_generic_lambda<int>() != 12) return 9;
  if (tmpl_return_lambda<int>()(0) != 2) return 10;
  if (nontempl_repro1_K() != 3) return 11;
  if (nontempl_repro2_sizeof_I() != 12) return 12;
  if (nontempl_local_class_K_I() != 36) return 13;
  if (nontempl_nested_expand() != 33) return 14;
  if (nontempl_nested_generic_lambda() != 12) return 15;
  if (nontempl_lambda_conv_ptr() != 25) return 16;
  if (nontempl_return_lambda()(0) != 2) return 17;
  return 0;
}
