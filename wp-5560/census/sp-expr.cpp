using info = decltype(^^int);
int f(); extern int v; struct S { int a; static int s; int g(); }; enum { e }; template<class T> int ft(); template<class T> constexpr int vt = 1;
int a1() { return [: ^^f :](); }        int c1() { return f(); }
int a2() { return [: ^^v :]; }          int c2() { return v; }
int a3() { return [: ^^e :]; }          int c3() { return e; }
int a4() { return [: ^^S::s :]; }       int c4() { return S::s; }
auto a5 = &[: ^^S::a :];                auto c5 = &S::a;
auto a6 = &[: ^^S::g :];                auto c6 = &S::g;
int a7() { return template [: ^^ft :]<int>(); }  int c7() { return ft<int>(); }
int a8() { return template [: ^^vt :]<int>; }    int c8() { return vt<int>; }
int a9() { return [: ^^ft<int> :](); }
