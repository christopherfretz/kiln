// [temp.variadic]/8, [expr.prim.req.general]/5:
// two packs of equal length, one or both behind the failed requirement.
//@ expect: run
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = true;
struct X {};
struct Y { using type = int; };
struct Z {};
template <bool B> struct Q { static constexpr bool v = B; };
template <class...> struct L { static constexpr int n = 7; };
template <class T, class... Us> struct O {
  template <class... Ts> static constexpr int f(L<Ts...>) {
    int n = 0;
    ((n += requires { requires No<T>; sizeof(Us); sizeof(Ts); } ? 100 : 1), ...);
    ((n += requires { requires Yes<Us>; requires No<T>; sizeof(Ts); } ? 100 : 1), ...);
    ((n += requires { requires Yes<Ts>; requires No<T>; sizeof(Us); } ? 100 : 1), ...);
    return n;
  }
};
int main() { return O<X, Z, Z>::f(L<X, Y>{}) == 6 && O<X>::f(L<>{}) == 0 ? 0 : 1; }
