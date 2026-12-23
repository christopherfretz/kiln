using info = decltype(^^int);
struct S { int a; static int s; int g(); static int sg(); enum { me = 3 }; template<class T> int mt(); template<class T> static int vt; template<class T> struct MC { }; template<class T> using MA = T; int b : 3; union { int u; }; };
constexpr info a1 = ^^S::me;    int c1 = S::me;
constexpr info a2 = ^^S::mt;    int c2(S s) { return s.mt<int>(); }
constexpr info a3 = ^^S::mt<int>; auto c3 = &S::mt<int>;
constexpr info a4 = ^^S::vt;    int c4() { return S::vt<int>; }
constexpr info a5 = ^^S::vt<int>;
constexpr info a6 = ^^S::MC;    S::MC<int> c6;
constexpr info a7 = ^^S::MC<int>;
constexpr info a8 = ^^S::MA;    S::MA<int> c8;
constexpr info a9 = ^^S::u;     int S::* c9 = &S::u;
constexpr info b1 = ^^S::b;     int c10(S s) { return s.b; }
constexpr info b2 = ^^S::sg;    int c11() { return S::sg(); }
