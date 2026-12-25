// [temp.variadic]/8, [expr.prim.req.general]/5:
// a pack named only behind a failed requirement, in the body of a concept.
//@ expect: run
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = true;
struct X {};
struct Y { using type = int; };
struct Z {};
template <bool B> struct Q { static constexpr bool v = B; };
template <class...> struct L { static constexpr int n = 7; };
template <class T, class... Ts> concept All = (!requires { requires No<T>; sizeof(Ts); } && ...);
template <class T, class... Ts> concept Any = (requires { requires No<T>; sizeof(Ts); } || ...);
template <class T, class... Ts> concept Ty = (!requires { typename T::nope; typename L<Ts>; } && ...);
int main() {
  if (!All<X, Z, Z> || !All<X, Z> || !All<X>) return 1;
  if (Any<X, Z, Z> || Any<X>) return 2;
  if (!Ty<X, Z, Z>) return 3;
}
