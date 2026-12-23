#include <compare>
struct Y { static constexpr bool v = true; int m = 1; };
template<class T> concept Has = requires(T t) { t.m; };
// eq: implicit ==
template<class T> struct Eq { int v; T t() const; std::strong_ordering operator<=>(const Eq &) const requires requires { this->t().m; } && (T::v) = default; };
bool eq = Eq<Y>{1} == Eq<Y>{1};
template<class T> struct EqF { int v; T t() const; friend std::strong_ordering operator<=>(const EqF &, const EqF &) requires (T::v) && Has<T> = default; };
bool eqf = EqF<Y>{1} == EqF<Y>{1};
// guide: implicit guide of a constrained constructor / class head
template<class T> struct Gd { T t; Gd(T a) requires (T::v) && requires { a.m; } : t(a) {} };
Gd gd{Y{}};
template<class T> requires (T::v) struct Gh { T t; Gh(T a) : t(a) {} };
Gh gh{Y{}};
// alias guide
template<class T> requires (T::v) struct Ga { T t; int n; Ga(T a, int) requires requires { a.m; } : t(a) {} };
template<class T> using GaA = Ga<T>;
GaA ga{Y{}, 1};
// written guide with a clause
template<class T> struct Gw { T t; template<class U> Gw(U, int); };
template<class T> requires (T::v) Gw(T, int) -> Gw<T>;
Gw gw{Y{}, 1};
// inherited constructor
template<class T> struct Ib { Ib(T a) requires (T::v) && requires { a.m; } {} };
template<class T> struct Id : Ib<T> { using Ib<T>::Ib; };
Id<Y> id{Y{}};
#if __cplusplus > 202002L
Id idg{Y{}};
#endif
// abbreviated template
auto ab(auto a) requires (decltype(a)::v) { return a.m; }
int abu = ab(Y{});
template<class T> struct Am { int f(auto a) requires (T::v) && requires { a.m; } { return a.m; } };
int amu = Am<Y>{}.f(Y{});
int ac(Has auto a) { return a.m; } int acu = ac(Y{});
// lambdas in a template
template<class T> int lam(T t) { return [](T a) requires (T::v) { return a.m; }(t) + [](auto a) requires (decltype(a)::v) { return a.m; }(t) + [&]<class U>(U a) requires (U::v) && Has<T> { return a.m; }(t); }
int lamu = lam(Y{});
// lambda not in a template
int lnt = [](auto a) requires (decltype(a)::v) { return a.m; }(Y{}) + []<class U>(U a) requires (U::v) { return a.m; }(Y{});
// conversion function of a lambda
template<class T> int lamc(T t) { int (*p)(T) = [](T a) requires (T::v) { return a.m; }; return p(t); }
int lamcu = lamc(Y{});
// lambda in an alias template
template<class T> using LA = decltype([](T a) requires (T::v) { return a.m; });
int lau = LA<Y>{}(Y{});
// explicit specialization of a member template
template<class T> struct Xs { template<class U> requires (U::v) int f(U u) { return 0; } };
template<> template<class U> requires (U::v) int Xs<int>::f(U u) { return u.m; }
int xs = Xs<int>{}.f(Y{});
// member function, member template, destructor, conversion
template<class T> struct Mf { T t; int f() requires (T::v) { return 0; } template<class U> int g(U) requires (T::v && U::v) { return 0; } operator int() const requires (T::v) { return 0; } ~Mf() requires (T::v) {} };
int mf() { Mf<Y> m; return m.f() + m.g(Y{}) + int(m); }
