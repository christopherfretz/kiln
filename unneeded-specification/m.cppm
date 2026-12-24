export module m;
export template <class U> struct Spec { Spec() noexcept(U::nope); };
export struct Own {};
export struct S { Spec<Own> s; };
export template <class T> int f() { return __is_constructible(S); }
