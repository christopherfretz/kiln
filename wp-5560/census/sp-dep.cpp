using info = decltype(^^int);
template<class T> int a1(T o) { return o.[: ^^T::a :]; }
template<class T> int a2() { return [: ^^T::s :]; }
template<class T> auto a3() { return typename [: ^^typename T::M :]{}; }
template<class T> int a4() { return [: ^^T :]::s; }
template<class T> int c1(T o) { return o.T::a; }
template<class T> int c2() { return T::s; }
struct S { int a; static int s; struct M { }; };
int z1 = a1(S{}) + a2<S>() + a4<S>() + c1(S{}) + c2<S>(); auto z3 = a3<S>();
