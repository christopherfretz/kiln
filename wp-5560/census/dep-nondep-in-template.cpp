using info = decltype(^^int);
int f(); extern int v; namespace n { int x(); } template<class T> struct CT { }; template<class T> int ft(); template<class T> constexpr int vt = 1; template<class T> concept C = true; struct S { int a; };
template<class T> consteval info a1() { return ^^f; }
template<class T> consteval info a2() { return ^^v; }
template<class T> consteval info a3() { return ^^n; }
template<class T> consteval info a4() { return ^^CT; }
template<class T> consteval info a5() { return ^^ft; }
template<class T> consteval info a6() { return ^^C; }
template<class T> consteval info a7() { return ^^S::a; }
template<class T> consteval info a8() { return ^^n::x; }
template<class T> int c1() { return f() + v + n::x() + ft<int>(); }
template<class T> auto c7() { return &S::a; }
constexpr info u[] = { a1<int>(), a2<int>(), a3<int>(), a4<int>(), a5<int>(), a6<int>(), a7<int>(), a8<int>() };
int z = c1<int>(); auto z7 = c7<int>();
