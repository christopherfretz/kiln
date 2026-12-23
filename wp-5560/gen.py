import os
rows=[l for l in '''alias-template|template<class T> using AT = T;|AT|AT<int> c1; q::AT<int> c2;
alias|using A = int;|A|A c1; q::A c2;
class-specialisation|template<class T> struct CT { };|CT<int>|CT<int> c1; q::CT<int> c2;
class-template|template<class T> struct CT { };|CT|CT<int> c1; q::CT<int> c2;
concept|template<class T> concept C = true;|C|constexpr bool c1 = C<int>; constexpr bool c2 = q::C<int>;
data-member|struct S { int a; };|S::a|int S::* c1 = &S::a; int q::S::* c2 = &q::S::a;
enumerator|enum { e = 1 };|e|int c1() { return e; } int c2() { return q::e; }
function-template|template<class T> int ft() { return 0; }|ft|int c1() { return ft<int>(); } int c2() { return q::ft<int>(); }
function|int f();|f|int c1() { return f(); } int c2() { return q::f(); }
member-function|struct S { int g(); };|S::g|int (S::*c1)() = &S::g; int (q::S::*c2)() = &q::S::g;
member-type|struct S { struct M { }; };|S::M|S::M c1; q::S::M c2;
namespace-alias|namespace m { int x(); } namespace na = m;|na|int c1() { return na::x(); } int c2() { return q::na::x(); }
namespace|namespace n { int x(); }|n|int c1() { return n::x(); } int c2() { return q::n::x(); }
scoped-enumerator|enum class E { e1 };|E::e1|E c1 = E::e1; q::E c2 = q::E::e1;
static-data-member|struct S { static int s; };|S::s|int c1() { return S::s; } int c2() { return q::S::s; }
type|struct S { };|S|S c1; q::S c2;
variable-template|template<class T> constexpr int vt = 1;|vt|int c1() { return vt<int>; } int c2() { return q::vt<int>; }
variable|extern int v;|v|int c1() { return v; } int c2() { return q::v; }'''.split('\n')]
print(len(rows))
for r in rows:
    n,d,x,c=r.split('|')
    a,b=c.split('} ') if False else (None,None)
    # split controls: second starts at the token containing q::
    import re
    m=re.search(r'(?<=[;}]) (?=(int|constexpr bool|q::|E|int \()[^;]*q::|q::)',c)
    i=m.start()
    open(f'$B/wp-5560-probes/client/{n}.cpp','w').write(f'''using info = decltype(^^int);
{d}
namespace q {{ {d} }}
constexpr info r1 = ^^{x};  // operand
constexpr info r2 = ^^q::{x};  // operand-qualified
constexpr info r3 = ^^::{x};  // operand-global
{c[:i]}  // control
{c[i+1:]}  // control-qualified
''')
