export module m;
export struct B1 { constexpr int m() const { return 1; } }; 
export struct B2 { constexpr int m() const { return 2; } };
export namespace N { using B = B1; }
export struct HN { struct N { using B = B2; }; };
export template <class T> struct P {};
export template <class T> struct P<T *> : B1, B2, T { friend constexpr int qq(const P<T *> *c) { return c->N::B::m(); } };
export constexpr P<HN *> obj{};
export constexpr int v = qq(&obj);
export constexpr int w2 = v + 0;
