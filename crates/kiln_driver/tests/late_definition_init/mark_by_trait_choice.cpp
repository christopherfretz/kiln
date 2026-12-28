// What a type trait can choose, and what it cannot: another declaration used
// the same functions after `f` was defined. The pairs `yes_*` and `no_*` have
// the same constant in a function that the trait can choose, and in one that
// it cannot.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
struct Explicit { template <class U> explicit(LATE(U)) Explicit(U) {} };
struct Default { template <class U, int = 1 / LATE(U)> Default(U) {} };
struct Bound { template <class U> Bound(U, char (*)[LATE(U)] = 0) {} };
struct Parameter { Parameter(Default, int) {} };
struct Convert { template <class U, int = 1 / LATE(U)> operator U() const { return 0; } };
struct Name { template <class U, int = 1 / LATE(U)> int g(U) { return 0; } };
struct Equal { template <class U, int = 1 / LATE(U)> int operator=(U) { return 0; } };
struct Plus { template <class U, int = 1 / LATE(U)> int operator+=(U) { return 0; } };
struct Call { template <class U, int = 1 / LATE(U)> int operator()(U) { return 0; } };
struct Throw { template <class U> Throw(U) noexcept(LATE(U)) {} };
struct Argument { Argument(Throw, int) noexcept {} };
template <class T> struct X {
  static int yes_explicit, yes_default, yes_bound, yes_parameter, yes_convert, yes_equal, yes_noexcept,
      yes_argument, no_name, no_plus, no_call, no_noexcept;
};
#define DEFINE(name, ...) template <class T> int X<T>::name = __VA_ARGS__
DEFINE(yes_explicit, __is_convertible(T, Explicit));
DEFINE(yes_default, __is_constructible(Default, T));
DEFINE(yes_bound, __is_constructible(Bound, T));
DEFINE(yes_parameter, __is_constructible(Parameter, T, int));
DEFINE(yes_convert, __is_constructible(T, Convert));
DEFINE(yes_equal, __is_assignable(Equal &, T));
DEFINE(yes_noexcept, __is_nothrow_constructible(Throw, T));
DEFINE(yes_argument, __is_nothrow_constructible(Argument, T, int));
DEFINE(no_name, __is_constructible(Name, T));
DEFINE(no_plus, __is_assignable(Plus &, T));
DEFINE(no_call, __is_constructible(Call, T));
DEFINE(no_noexcept, __is_constructible(Throw, T));
using I = X<int>;
int r = I::yes_explicit + I::yes_default + I::yes_bound + I::yes_parameter + I::yes_convert +
        I::yes_equal + I::yes_noexcept + I::yes_argument + I::no_name + I::no_plus + I::no_call + I::no_noexcept;
constexpr int f() { return 7; }
int second() {
  Explicit(1), Default(1), Bound(1), (void)int(Convert()), Name().g(1), Equal() = 1, Plus() += 1, Call()(1);
  return noexcept(Throw(1));
}
int main() { return r; }
