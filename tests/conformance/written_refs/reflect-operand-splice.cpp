// The operand of `^^` inside a splice in the written-reference table
// (WP-5560, spec/ast.md §18.4.1): `[: ^^X :]` has the entry of `^^X` in
// every position of a splice, beside the name written without it.
//@ written-refs: reflect-operand-splice.refs
//@ std: c++26
//@ args: -freflection
//@ skip(clang): clang does not implement P2996 reflection
struct S { int a; static int s; int g(); struct M { }; template <class T> int mt(); };
int f(); extern int v;
template <class T> int ft();
template <class T> struct CT { static int s; };
template <class T> int CT<T>::s = 0;
namespace q { namespace n { int x(); int y; enum E { e }; } }

int expression() { return [: ^^f :]() + [: ^^v :] + [: ^^S::s :]; }
int expression_control() { return f() + v + S::s; }
int template_id() { return template [: ^^ft :]<int>(); }
int template_id_control() { return ft<int>(); }
int S::*address = &[: ^^S::a :];
int S::*address_control = &S::a;
int member(S o, S *p) { return o.[: ^^S::a :] + p->[: ^^S::g :]() + o.template [: ^^S::mt :]<int>(); }
int member_control(S o, S *p) { return o.a + p->g() + o.template mt<int>(); }
typename [: ^^S :] type1; typename [: ^^CT :]<int> type2;
S type_control1; CT<int> type_control2;
int scope() { return [: ^^q::n :]::x() + [: ^^S :]::s + template [: ^^CT :]<int>::s; }
int scope_control() { return q::n::x() + S::s + CT<int>::s; }
struct D1 : [: ^^S :] { }; struct D2 : [: ^^CT :]<int> { };
struct D3 : S { }; struct D4 : CT<int> { };
namespace alias = [: ^^q::n :];
namespace alias_control = q::n;
void directive() { using namespace [: ^^q::n :]; y = 1; }
void directive_control() { using namespace q::n; y = 1; }
void enumeration() { using enum [: ^^q::n::E :]; int i = e; }
void enumeration_control() { using enum q::n::E; int i = e; }

template <decltype(^^int) R> struct G { };
G<^^f> argument1; G<^^q::n> argument2; G<^^CT> argument3; G<^^S::a> argument4;
template <int (*F)()> struct H { };
H<&[: ^^f :]> argument5;
H<&f> argument_control;
