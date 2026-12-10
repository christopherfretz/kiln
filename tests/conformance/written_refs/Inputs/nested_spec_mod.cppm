export module nsm;
export template <class X> struct T { using type = X; };
export template <class X> using AT = typename T<X>::type;
export template <class X> constexpr int vt = sizeof(typename T<X>::type);
export template <class X> constexpr int vt2 = vt<X> + vt<X*>;
export template <class X> constexpr int vt3 = vt2<X> + vt2<const X>;
export template <class X> struct G { static constexpr int touch = sizeof(X); };
export template <class X> constexpr bool vb = G<X>::touch;
export template <class X> int f(X x, int q = G<X>::touch + vt2<X>) { return q + (int)x; }
export template <class X> struct P { X a; X b; };
export template <class X> constexpr int vd = P<X>{.a = 1, .b = 2}.b + (int)sizeof(AT<X>);
export inline int module_use() { return vt3<int> + vb<long> + f<int>(1) + vd<short>; }
