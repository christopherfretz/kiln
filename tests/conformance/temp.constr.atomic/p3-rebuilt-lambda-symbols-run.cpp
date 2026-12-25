// [temp.constr.atomic]/3: the names of functions whose lambdas wait for the
// parameter `X` of the generic lambda around them (WP-5697, spec/sema-lambda.md
// §9). `returned`, `parameter`: the array bound in the type of `l` stays an
// expression, as g++ writes it. `body`: `c` is the second lambda of the
// body, `UlS0_E0_`, at clang 19 compatibility too. The names in
// Inputs/p3-rebuilt-lambda-symbols.cpp are those of g++ 16.1 for `returned` and of
// g++ 14.2, 16.1 and clang 22 for `body`. For `parameter` g++ numbers the lambda in the
// bound `UlTL0__E0_` where kiln writes `UlTL0__E_`. The program links only with
// these names.
//@ std: c++20
//@ expect: run
//@ args: %{test_dir}/Inputs/p3-rebuilt-lambda-symbols.cpp
//@ stdout: 1 3 7
//@ skip(clang): clang 19 and 22 crash on this program
//@ skip(gcc): g++ numbers the lambda in the parameter type one higher
extern "C" int printf(const char *, ...);
template <class T> inline int returned() {
  auto l = []<class X>(X) -> char (*)[sizeof([](auto) requires (sizeof(X) == 4) { return 'a'; }(0))] {
    static int n;
    ++n;
    return nullptr;
  };
  l(T());
  return 0;
}
template <class T> inline int parameter() {
  auto l = []<class X>(X, char (*)[sizeof([](auto) requires (sizeof(X) == 4) { return 'a'; }(0))]) {
    static int n;
    return n += 3;
  };
  return l(T(), nullptr);
}
template <class T> inline int body() {
  auto l = []<class X>(X) {
    int s = (int)sizeof([](auto) requires (sizeof(X) == 4) { return 'a'; }(0));
    auto c = [](auto) {
      static int n;
      return n += 7;
    };
    return c(s);
  };
  return l(T());
}
int returned_count(), parameter_count(), body_count();
int main() {
  returned<int>();
  parameter<int>();
  body<int>();
  printf("%d %d %d\n", returned_count(), parameter_count(), body_count());
}
