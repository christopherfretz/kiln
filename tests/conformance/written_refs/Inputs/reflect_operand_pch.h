// The operands of `^^` in a PCH prefix (WP-5560, spec/ast.md §18.4.1),
// restored by reflect-operand-pch.cpp and included as text by
// reflect-operand-pch-include.cpp.
using info = decltype(^^int);
int f(); extern int v; int hidden();
namespace n { int x(); int hidden(); constexpr info inner = ^^hidden; }
struct S { int a; ~S(); }; template <class T> struct CT { }; template <class T> concept C = true;
template <class T> int ft();
inline constexpr info hf = ^^f, hv = ^^v, hn = ^^n, ha = ^^S::a, hs = ^^S, ht = ^^CT, hc = ^^C, hq = ^^n::x;
template <class T> constexpr info pa = ^^T::a;
template <class T> constexpr info pf = ^^ft<T>;
template <class T> constexpr info pd = ^^T::~T;
template <class T> constexpr info pn = ^^f;
template <auto...> struct Values { };
