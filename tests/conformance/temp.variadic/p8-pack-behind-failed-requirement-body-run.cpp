// [temp.variadic]/8, [expr.prim.req.general]/5:
// the same in a function body: if constexpr, folds over && || and the comma, a call's arguments.
//@ expect: run
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = true;
struct X {};
struct Y { using type = int; };
struct Z {};
template <bool B> struct Q { static constexpr bool v = B; };
template <class...> struct L { static constexpr int n = 7; };
template <class... T> constexpr int count(T... t) { return (0 + ... + int(t)); }
template <class T, class... Ts> constexpr int f() {
  if constexpr ((requires { requires No<T>; sizeof(Ts); } || ...)) return 1;
  int n = 0;
  ((n += requires { typename T::nope; sizeof(Ts); } ? 100 : 1), ...);
  return n * 10 + count(!requires { requires No<T>; typename L<Ts>; }...);
}
int main() {
  if (f<X, Z, Z>() != 22) return 1;
  if (f<X, Z>() != 11) return 2;
  if (f<X>() != 0) return 3;
}
