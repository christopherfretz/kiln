// [temp.variadic]/8, [expr.prim.req.general]/5:
// the same in a requires-clause that selects an overload or a partial specialization.
//@ expect: run
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = true;
struct X {};
struct Y { using type = int; };
struct Z {};
template <bool B> struct Q { static constexpr bool v = B; };
template <class...> struct L { static constexpr int n = 7; };
template <class T, class... Ts> requires (!requires { requires No<T>; sizeof(Ts); } && ...)
constexpr int f(int) { return 1; }
template <class T, class... Ts> constexpr int f(...) { return 2; }
template <class T, class... Ts> struct S { static constexpr int n = 2; };
template <class T, class... Ts> requires (!requires { requires No<T>; sizeof(Ts); } && ...)
struct S<T*, Ts...> { static constexpr int n = 1; };
int main() {
  if (f<X, Z, Z>(0) != 1 || f<X>(0) != 1) return 1;
  if (S<X*, Z, Z>::n != 1 || S<X*>::n != 1 || S<X, Z>::n != 2) return 2;
}
