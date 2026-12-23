using info = decltype(^^int);
int f(); struct S { int a; };
template<info R = ^^f> struct G { };
G<> g1;
template<class T, info R = ^^T::a> struct H { };
H<S> h1;
template<auto P = &f> struct GC { }; GC<> c1;
template<class T, auto P = &T::a> struct HC { }; HC<S> h2;
consteval int fn(info r = ^^f) { return 1; }
constexpr int z = fn();
