// [temp.variadic]/8, [expr.prim.req.general]/5:
// the same in a return type, an alias template and a class template.
//@ expect: run
//@ oracle: gcc
//@ skip(clang): clang 19 crashes on the return type; clang 22 passes
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = true;
struct X {};
struct Y { using type = int; };
struct Z {};
template <bool B> struct Q { static constexpr bool v = B; };
template <class...> struct L { static constexpr int n = 7; };
template <class T, class... Ts> constexpr auto f(int) -> Q<(!requires { requires No<T>; sizeof(Ts); } && ...)> { return {}; }
template <class T, class... Ts> using A = Q<(!requires { requires No<T>; sizeof(Ts); } && ...)>;
template <class T, class... Ts> struct C {
  static constexpr bool v = (!requires { requires No<T>; sizeof(Ts); } && ...);
};
int main() {
  if (!decltype(f<X, Z, Z>(0))::v) return 1;
  if (!A<X, Z, Z>::v || !A<X>::v) return 2;
  if (!C<X, Z, Z>::v || !C<X>::v) return 3;
}
