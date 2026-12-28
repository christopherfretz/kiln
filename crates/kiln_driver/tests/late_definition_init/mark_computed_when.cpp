// What a computed constant of a class can depend on ends where it was
// computed. `Early` and `Between` were before `f` is defined, so `X<int>::early`
// and `X<int>::between` do not depend on it; `Late` was after.
constexpr int f();
template <class T> struct Early { enum { v = __builtin_constant_p(f() + 0 * sizeof(T)) }; };
template <class T> struct Between { enum { v = __builtin_constant_p(f() + 0 * sizeof(T)) }; };
template <class T> struct Late { enum { v = __builtin_constant_p(f() + 0 * sizeof(T)) }; };
template <class T> struct X { static int early, between, late; };
template <class T> int X<T>::early = Early<T>::v + 1;
template <class T> int X<T>::between = Between<T>::v + 1;
template <class T> int X<T>::late = Late<T>::v + 1;
int one = Early<int>::v;
int use() { return X<int>::early * 9 + X<int>::between * 3 + X<int>::late; }
int two = Between<int>::v;
constexpr int f() { return 7; }
int three = Late<int>::v;
int main() { return use(); }
