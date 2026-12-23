using info = decltype(^^int);
namespace q { namespace n { int x(); int y(); struct T { }; } namespace na = n; }
int a1() { return [: ^^q::n :]::x(); }  int c1() { return q::n::x(); }
int a2() { return [: ^^q::na :]::x(); } int c2() { return q::na::x(); }
int a3() { return [: ^^:: :]::q::n::x(); }
namespace b1 = [: ^^q::n :];            namespace d1 = q::n;
namespace b2 = [: ^^q::na :];           namespace d2 = q::na;
int a4() { using namespace [: ^^q::n :]; return x(); }  int c4() { using namespace q::n; return x(); }
int a5() { using [: ^^q::n :]::y; return y(); }         int c5() { using q::n::y; return y(); }
[: ^^q::n :]::T a6;                     q::n::T c6;
