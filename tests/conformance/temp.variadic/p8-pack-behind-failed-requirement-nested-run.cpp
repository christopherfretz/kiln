// [temp.variadic]/8, [expr.prim.req.general]/5:
// a requires-expression inside a requires-expression, and an expansion inside the pattern.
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
  if (!(requires { requires requires { requires No<T>; sizeof(Ts); }; } || ...)) n += 1;
  if ((requires { requires !requires { requires No<T>; sizeof(Ts); }; } && ...)) n += 2;
  if (requires { requires (!requires { requires No<T>; sizeof(Ts); } && ...); }) n += 4;
  if (!(requires { requires No<T>; requires (L<Ts, Ts...>::n == 7); } || ...)) n += 8;
  return n;
}
int main() { return f<X, Z, Z>() == 15 && f<X>() == 15 ? 0 : 1; }
