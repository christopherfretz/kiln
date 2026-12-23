using info = decltype(^^int);
struct S { int a; };
template<class T, info R = ^^T::a> struct Q {};
Q<S> q;
template<class T, int T::*R = &T::a> struct C {};
C<S> c;
template<class T, info R = ^^T::a> void fq() {}
template<class T, int T::*R = &T::a> void fc() {}
void g() { fq<S>(); fc<S>(); }
