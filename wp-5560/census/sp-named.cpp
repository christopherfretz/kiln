using info = decltype(^^int);
int f(); namespace n { int x(); } struct S { int a; }; template<class T> struct CT { };
constexpr info rf = ^^f, rn = ^^n, rs = ^^S, ra = ^^S::a, rt = ^^CT;
int a1() { return [: rf :]() + [: rn :]::x() + S{}.[: ra :]; }
typename [: rs :] a2; typename [: rt :]<int> a3; struct A4 : [: rs :] { }; namespace al = [: rn :];
int a5() { using namespace [: rn :]; return x(); }
