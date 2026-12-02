// [expr.prim.lambda.capture]/6 (P2036R3): a generic (or templated) lambda
// whose trailing requires-clause names its own init-capture, called at run
// time so its call operator is emitted and mangled (WP-3926). Found by a
// tooling client.
//@ expect: run
//@ std: c++23
//@ skip(clang): clang 19 and 22 crash (SIGSEGV) mangling a lambda's requires-clause that names its own init-capture
//@ skip(gcc): GCC 16 rejects init-captures in the requires-clause
//@ stdout: 3 33 13 14 15 17 42 7
#include <cstdio>

int single_capture() {
  auto lam = [x = 1](auto t) requires requires { x + t; } { return x + t; };
  return lam(2);
}

int multi_capture() {
  auto lam = [x = 10, y = 20](auto t) requires requires { x + y + t; } {
    return x + y + t;
  };
  return lam(3);
}

template <class T>
int generic_in_template(T v) {
  auto lam = [x = v](auto t) requires requires { x + t; } { return x + t; };
  return lam(3);
}

template <class T>
int nongeneric_in_template(T v) {
  auto lam = [x = v](int a) requires requires { x + a; } { return x + a; };
  return lam(4);
}

int mutable_capture() {
  auto lam = [x = 5](auto t) mutable requires requires { x += t; } {
    x += t;
    return x;
  };
  (void)lam(4);
  return lam(6);
}

int deducing_this_capture() {
  auto lam = [x = 7](this auto &&, auto t) requires requires { x + t; } {
    return x + t;
  };
  return lam(10);
}

int nested_generic() {
  auto outer = [x = 10](auto a) requires requires { x + a; } {
    auto inner = [y = x + a, &x](auto b) requires requires { y + x + b; } {
      return y + x + b;
    };
    return inner(2);
  };
  return outer(20);
}

template <class... Ts>
int pack_capture(Ts... ts) {
  auto lam = [...xs = ts](auto t) requires requires { (xs + ... + t); } {
    return (xs + ... + t);
  };
  return lam(1);
}

int main() {
  std::printf("%d %d %d %d %d %d %d %d\n",
              single_capture(),
              multi_capture(),
              generic_in_template(10),
              nongeneric_in_template(10),
              mutable_capture(),
              deducing_this_capture(),
              nested_generic(),
              pack_capture(1, 2, 3));
}
