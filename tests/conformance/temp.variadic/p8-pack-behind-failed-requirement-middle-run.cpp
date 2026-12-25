// [temp.variadic]/8, [expr.prim.req.general]/5:
// a failed requirement in the middle, and compound and nested requirements naming the pack.
//@ expect: run
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = true;
struct X {};
struct Y { using type = int; };
struct Z {};
template <bool B> struct Q { static constexpr bool v = B; };
template <class...> struct L { static constexpr int n = 7; };
template <class T, class... Ts> constexpr int f() {
  int n = 0;
  if (!(requires { requires Yes<T>; requires No<T>; sizeof(Ts); } || ...)) n += 1;
  if (!(requires { requires No<T>; { Ts{} } noexcept; } || ...)) n += 2;
  if (!(requires { requires No<T>; requires Yes<Ts>; } || ...)) n += 4;
  if (!(requires { requires No<T>; typename Ts::type; } || ...)) n += 8;
  return n;
}
int main() { return f<X, Y, Y>() == 15 && f<X>() == 15 && f<X, Z>() == 15 ? 0 : 1; }
