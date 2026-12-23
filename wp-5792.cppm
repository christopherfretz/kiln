export module m;
export template<int I> struct Lg { static constexpr int f(){ return I; } };
export namespace N { using B = Lg<1>; }
export struct HN { struct N { using B = Lg<2>; }; };
export template<class T> constexpr int h(){ struct L : T, Lg<1>, Lg<2> {}; L l{}; return l.N::B::f(); }
export constexpr int v = h<HN>();
export template<class T> constexpr int w = h<T>();
export constexpr int w2 = w<HN>;
