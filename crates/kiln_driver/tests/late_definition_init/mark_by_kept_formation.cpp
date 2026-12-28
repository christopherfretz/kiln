// The specialization of a function template was formed, or could not be, before
// `f` was defined, and is kept: what its signature and its explicit-specifier
// computed counts for each later use, a failure too.
constexpr int f();
#define LATE(T) __builtin_constant_p(f() + 0 * sizeof(T))
struct Formed { template <class U> Formed(U, char (*)[LATE(U) ? 1 : -1] = 0) {} };
struct Failed { template <class U> Failed(U, char (*)[LATE(U) ? -1 : 1] = 0) {} };
struct Explicit { template <class U> explicit(1 / !LATE(U)) Explicit(U) {} };
template <class U> char (&result(U))[LATE(U) ? 1 : 2];
template <class U> char (&chosen(U, long))[3];
template <class U> char (&chosen(U, int, char (*)[LATE(U) ? 1 : -1] = 0))[4];
struct Plain { template <class U> Plain(U, char (*)[sizeof(U)] = 0) {} };
template <class T> struct X {
  static int formed, failed, failed_explicit, result_type, overload, plain;
};
#define DEFINE(name, ...) template <class T> int X<T>::name = __VA_ARGS__
DEFINE(formed, __is_constructible(Formed, T));
DEFINE(failed, __is_constructible(Failed, T));
DEFINE(failed_explicit, __is_constructible(Explicit, T));
DEFINE(result_type, sizeof(result(T())));
DEFINE(overload, sizeof(chosen(T(), 1)));
DEFINE(plain, __is_constructible(Plain, T));
using I = X<int>;
int r = I::formed + I::failed + I::failed_explicit + I::result_type + I::overload + I::plain;
constexpr int f() { return 7; }
int second() {
  return __is_constructible(Formed, int) + __is_constructible(Failed, int) + __is_constructible(Explicit, int) +
         sizeof(result(1)) + sizeof(chosen(1, 1)) + __is_constructible(Plain, int);
}
int main() { return r; }
