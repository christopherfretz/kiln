// [temp.inst]/8, [basic.def.odr]/8 (WP-6492): the body of a lambda in the declarator
// of a function or generic lambda whose template parameters are all `auto`. clang 22 takes
// the body for ordinary code in every part of a function's declarator, called or not (not
// in a member's `noexcept` and default arguments, which are parsed later). In
// a generic lambda's it does so in the parameters only: after them the call operator is
// the context, and the body in its `noexcept`, return type or requires-clause is a part of
// the template. With a written head it always is.
//@ expect: run
//@ std: c++20
//@ skip(gcc): GCC uses A<&v<N>> everywhere
//@ requires: clang>=22
extern "C" int printf(const char *, ...);
int started[64];
int start(int i) {
  ++started[i];
  return i;
}
template <int N> int v = start(N);
template <int *P> struct A { int x = 1; };
template <class T> concept Any = true;
template <int> struct Int { using type = int; };

// 1-13: started, in a function in every place.
int by_requires(auto) requires ([] { return A<&v<1>>{}.x; }() == 1) { return 1; }
int by_noexcept(auto) noexcept([] { return A<&v<2>>{}.x; }() == 1) { return 1; }
auto by_return(auto) -> decltype([] { return A<&v<3>>{}.x; }()) { return 1; }
auto by_argument(auto) -> Int<[] { return A<&v<4>>{}.x; }()>::type { return 1; }
int by_parameter(auto, decltype([] { return A<&v<5>>{}.x; }())) { return 1; }
int pack(auto...) requires ([] { return A<&v<6>>{}.x; }() == 1) { return 1; }
int constrained(Any auto) requires ([] { return A<&v<7>>{}.x; }() == 1) { return 1; }
int called(auto) requires ([] { return A<&v<8>>{}.x; }() == 1) { return 1; }
struct S {
  S(auto) requires ([] { return A<&v<9>>{}.x; }() == 1) {}
  int member(auto) requires ([] { return A<&v<10>>{}.x; }() == 1) { return 1; }
  static auto shared(auto) -> decltype([] { return A<&v<11>>{}.x; }()) { return 1; }
  friend int befriended(S, auto) requires ([] { return A<&v<12>>{}.x; }() == 1) { return 1; }
};
// A lambda's declarator that is itself in the function's, and is not generic.
int inner(auto, int i = []() noexcept([] { return A<&v<13>>{}.x; }() == 1) { return 1; }()) {
  return i;
}

// 14-22: started, in the parameters of a generic lambda, also of one behind the parameters
// of a lambda that is not generic.
auto in_default = [](auto, int i = [] { return A<&v<14>>{}.x; }()) { return i; };
auto in_type = [](auto, decltype([] { return A<&v<15>>{}.x; }())) { return 1; };
auto in_plain_return = []() -> decltype(sizeof([](auto, int i = [] { return A<&v<18>>{}.x; }()) {
  return i;
})) { return 1; };
auto in_plain_noexcept = []() noexcept(sizeof([](auto, int i = [] { return A<&v<19>>{}.x; }()) {
  return i;
}) == 1) { return 1; };
auto in_generic_default = [](auto, int i = sizeof([](auto, int j = [] { return A<&v<20>>{}.x; }()) {
  return j;
})) { return i; };
int in_function_requires(auto) requires (sizeof([](auto, int i = [] { return A<&v<21>>{}.x; }()) {
  return i;
}) == 1) { return 1; }
int local_class(auto) noexcept([] {
  struct Local { int x = A<&v<22>>{}.x; };
  return Local{}.x;
}() == 1) { return 1; }
int lambda_parameters() {
  auto local = [](auto, int i = [] { return A<&v<16>>{}.x; }()) { return i; };
  // The default argument is in the parameters, the requires-clause is not.
  auto both = [](auto, int i = [] { return A<&v<17>>{}.x; }())
      requires ([] { return A<&v<31>>{}.x; }() == 1) { return i; };
  (void)both;
  return local(0);
}

// 31-48: never started, after the parameters of a generic lambda. clang 22 crashes on a
// call of one with a lambda in its requires-clause.
auto lambda_requires = [](auto) requires ([] { return A<&v<32>>{}.x; }() == 1) { return 1; };
auto lambda_noexcept = [](auto) noexcept([] { return A<&v<33>>{}.x; }() == 1) { return 1; };
auto lambda_return = [](auto) -> decltype([] { return A<&v<34>>{}.x; }()) { return 1; };
auto lambda_argument = [](auto) -> Int<[] { return A<&v<35>>{}.x; }()>::type { return 1; };
auto lambda_pack = [](auto...) requires ([] { return A<&v<36>>{}.x; }() == 1) { return 1; };
auto lambda_read = [](auto) noexcept([] { return v<37>; }() == 1) { return 1; };
int in_function() {
  auto local = [](auto) requires ([] { return A<&v<38>>{}.x; }() == 1) { return 1; };
  (void)local;
  return 1;
}
struct M {
  static inline auto shared = [](auto) noexcept([] { return A<&v<39>>{}.x; }() == 1) { return 1; };
};
// In a function's declarator too.
int nested(auto, int i = [](auto) noexcept([] { return A<&v<40>>{}.x; }() == 1) { return 1; }(0)) {
  return i;
}
auto twice = [](auto) noexcept(noexcept([](auto, int i = [] { return A<&v<44>>{}.x; }()) {
  return i;
})) { return 1; };
auto inner_noexcept = [](auto) -> decltype([](auto) noexcept([] { return A<&v<45>>{}.x; }() == 1) {
  return 1;
}) { return {}; };
int inner_requires(auto) requires (sizeof([](auto) requires ([] { return A<&v<46>>{}.x; }() == 1) {
  return 1;
}) == 1) { return 1; }
auto lambda_local_class = [](auto) noexcept([] {
  struct Local { int x = A<&v<47>>{}.x; };
  return Local{}.x;
}() == 1) { return 1; };
// A member's `noexcept`, and a written head, also around a generic lambda: never.
struct Late {
  int member(auto) noexcept([] { return A<&v<43>>{}.x; }() == 1) { return 1; }
};
template <class T> int written(T) requires ([] { return A<&v<41>>{}.x; }() == 1) { return 1; }
template <class T> int in_variable = [](auto, int i = [] { return A<&v<48>>{}.x; }()) {
  return i;
}(0, 1);
template <class T> auto mixed(T, auto) -> decltype([] { return A<&v<42>>{}.x; }()) { return 1; }

int main() {
  int bad = called(0) + called('a') + lambda_parameters() + in_function() + lambda_noexcept(0) != 5;
  for (int i = 1; i < 64; ++i)
    if (started[i] != (i <= 22)) {
      printf("%d started %d times\n", i, started[i]);
      bad = 1;
    }
  return bad;
}
