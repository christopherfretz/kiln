export module extent_var_init_mod;
export struct X { X(); };
export template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
export template <int N> struct I { static constexpr int n = N; };
export constexpr int fx() { return noexcept(Cl<long>()) ? 1 : 2; }
export template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
export constexpr int earlier() { return wv<Cl<long>>; }
export struct Conv { constexpr operator int() const { return fx(); } };
export struct Named { constexpr operator int() const { return wv<Cl<long>>; } };
export struct Member { constexpr int f() const { return fx(); } };
export struct Default { int i; constexpr Default(int j = fx()) : i(j) {} };
export struct Clean { constexpr operator int() const { return 2; } };
export template <class T> constexpr T va = Conv();
export template <class T> constexpr T vb = Named();
export template <class T> constexpr T vc = Member().f();
export template <class T> constexpr T vd = Default().i;
export template <class T> constexpr T ve = Clean();
export constexpr int use() { return va<int> + vb<int> + vc<int> + vd<int> + ve<int>; }
export inline constexpr int sum = use();
