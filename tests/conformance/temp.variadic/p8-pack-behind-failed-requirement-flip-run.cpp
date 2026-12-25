// [temp.variadic]/8, [expr.prim.req.general]/5:
// the elements still decide: the first requirement holds for one argument and fails for another.
//@ expect: run
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = true;
struct X {};
struct Y { using type = int; };
struct Z {};
template <bool B> struct Q { static constexpr bool v = B; };
template <class...> struct L { static constexpr int n = 7; };
template <class T> concept Big = sizeof(T) > 4;
template <class T, class... Ts> concept C = (requires { requires Big<T>; typename Ts::type; } && ...);
template <class T, class... Ts> constexpr int f() {
  int n = 0;
  ((n = n * 10 + (requires { requires Big<T>; typename Ts::type; } ? 1 : 2)), ...);
  return n;
}
int main() {
  if (f<long long, Y, Z>() != 12 || f<char, Y, Z>() != 22) return 1;
  if (!C<long long, Y, Y> || C<long long, Y, Z> || C<char, Y, Y>) return 2;
  if (!C<char> || !C<long long>) return 3;
}
