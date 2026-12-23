using info = decltype(^^int);
struct S { int a; static int s; int g(); template<class T> int mt(); };
int f(S o, S* p) { return o.[: ^^S::a :] + p->[: ^^S::a :] + o.[: ^^S::g :]() + o.[: ^^S::s :] + o.template [: ^^S::mt :]<int>(); }
int c(S o, S* p) { return o.S::a + p->S::a + o.S::g() + o.S::s + o.S::mt<int>(); }
