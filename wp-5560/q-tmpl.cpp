namespace n { template<class T> struct C {}; template<class T> using A = C<T>; template<class T> void f(); template<class T> int v = 0; template<class T> concept K = true; struct S{}; using U = S; enum E { e };}
constexpr auto a = ^^n::C;
constexpr auto b = ^^n::A;
constexpr auto c = ^^n::f;
constexpr auto d = ^^n::v;
constexpr auto e = ^^n::K;
constexpr auto f = ^^n::C<int>;
constexpr auto g = ^^n::A<int>;
constexpr auto h = ^^n::f<int>;
constexpr auto i = ^^n::v<int>;
constexpr auto j = ^^n::S;
constexpr auto k = ^^n::U;
constexpr auto l = ^^n::E;
