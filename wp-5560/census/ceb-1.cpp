using info = decltype(^^int);
int f(); extern int v; struct S { int a; }; namespace n { } consteval void use(info) { }
consteval { use(^^f); use(^^v); use(^^S::a); use(^^n); use(^^S); (void)f; }
struct Q { int b; consteval { use(^^b); use(^^f); use(^^Q::b); } };
template<class T> struct X { int b; consteval { use(^^T::a); use(^^b); use(^^f); } };
X<S> x;
template<class T> void g() { consteval { use(^^T::a); use(^^f); } } void h() { g<S>(); }
