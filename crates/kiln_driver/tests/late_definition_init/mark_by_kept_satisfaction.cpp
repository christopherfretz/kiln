// The answer of a concept is kept: whoever asks later depends on what the
// first check computed, after `f` was defined.
constexpr int f();
template <class T> concept No = !__builtin_constant_p(f() + 0 * sizeof(T));
template <class T> concept Through = No<T>;
template <class T> concept Early = sizeof(T) == 4;
struct S { template <class U> requires No<U> S(U) {} };
template <class T> struct Partial { static constexpr int v = 1; };
template <No T> struct Partial<T> { static constexpr int v = 2; };
template <class T> int g(T) { return 1; }
template <No T> char g(T) { return 1; }
template <class T> struct X { static int direct, through, choose, partial, overload, early; };
template <class T> int X<T>::direct = No<T>;
template <class T> int X<T>::through = Through<T>;
template <class T> int X<T>::choose = __is_constructible(S, T);
template <class T> int X<T>::partial = Partial<T>::v;
template <class T> int X<T>::overload = sizeof(g(T()));
template <class T> int X<T>::early = Early<T>;
using I = X<int>;
int r = I::direct + I::through + I::choose + I::partial + I::overload + I::early;
constexpr int f() { return 7; }
bool first = No<int>, second = Early<int>;
int main() { return r; }
