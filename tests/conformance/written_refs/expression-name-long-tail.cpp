// Names recorded after something the parser read past them (spec/ast.md
// §18.2.1, WP-4973): an operator- or literal-operator template-id in an
// expression is recorded once its template argument list is parsed, a
// using-declarator once its attributes are, `delete[]` once its operand
// is, and an operator once its right operand is. Each is measured when
// the parser finishes it, so a tail longer than the recent-token window
// (32 tokens) leaves the entry exact. `.*` and the digraph `<:` are one
// token each. Each long form follows a short one and gets the same
// entry.
//@ std: c++26
//@ args: -Wno-ignored-attributes
//@ written-refs: expression-name-long-tail.refs

#define OPX operator^
namespace d {
struct Big { long v; };
template<class T> Big operator^(const Big &, T) { return {}; }
template<char...> Big operator""_t() { return {}; }
struct S {
  template<class T> int operator()(T) const { return 0; }
  template<class T> int call(T) const;
  template<class T> int call_long(T) const;
};
struct B { int operator/(int) const; };
struct A { static void operator delete[](void *); };
struct V { int operator[](long) const; };
struct W { int operator->*(long) const; };
}
void e1() { d::Big a{}; (void)d::operator^<decltype(1L+(1))>(a, 1L); }
void e1_long() { d::Big a{}; (void)d::operator^<decltype(1L+(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1))>(a, 1L); }
void e2() { (void)d::operator""_t<'1'>(); }
void e2_long() { (void)d::operator""_t<'1','1','1','1','1','1','1','1','1','1','1','1','1','1','1','1','1','1','1','1'>(); }
void e3(d::S s) { (void)s.operator()<decltype(1L+(1))>(1L); }
void e3_long(d::S s) { (void)s.operator()<decltype(1L+(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1))>(1L); }
void e4(d::S *p) { (void)p->template operator()<decltype(1L+(1))>(1L); }
void e4_long(d::S *p) { (void)p->template operator()<decltype(1L+(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1))>(1L); }
void e5() { auto p = &d::operator^<decltype(1L+(1))>; (void)p; }
void e5_long() { auto p = &d::operator^<decltype(1L+(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1))>; (void)p; }
void e6() { d::Big a{}; (void)::d::operator^<decltype(1L+(1))>(a, 1L); }
void e6_long() { d::Big a{}; (void)::d::operator^<decltype(1L+(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1))>(a, 1L); }
void e7() { auto f = [](auto x) { return x; }; (void)f.template operator()<decltype(1L+(1))>(1L); }
void e7_long() { auto f = [](auto x) { return x; }; (void)f.template operator()<decltype(1L+(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1))>(1L); }
template<class T> int d::S::call(T t) const { return operator()<decltype(1L+(1))>(t); }
template<class T> int d::S::call_long(T t) const { return operator()<decltype(1L+(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1))>(t); }
void e9() { d::Big a{}; (void)d:: /*c*/ operator /*c*/ ^ /*c*/ <decltype(1L+(1))>(a, 1L); }
void e9_long() { d::Big a{}; (void)d:: /*c*/ operator /*c*/ ^ /*c*/ <decltype(1L+(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1))>(a, 1L); }
void e10() { d::Big a{}; (void)d::OPX<decltype(1L+(1))>(a, 1L); }
void e10_long() { d::Big a{}; (void)d::OPX<decltype(1L+(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1))>(a, 1L); }
struct U1 : d::B { using d::B::operator/ __attribute__((unused)); };
struct U1_long : d::B { using d::B::operator/ __attribute__((unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused)); };
template<class T> struct U3 : T { using T::operator/ __attribute__((unused)); };
template<class T> struct U3_long : T { using T::operator/ __attribute__((unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused, unused)); };
void e14(d::A *p) { delete[] ((1) ? p : p); }
void e14_long(d::A *p) { delete[] ((1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1) ? p : p); }
void e15(d::A *p) { delete /*c*/ [ ] ((1) ? p : p); }
void e15_long(d::A *p) { delete /*c*/ [ ] ((1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1) ? p : p); }
void e16(d::A *p) { ::delete[] ((1) ? p : p); }
void e16_long(d::A *p) { ::delete[] ((1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1) ? p : p); }
template<class T, class M> auto e17(T &t, M m) { return t .* ((1) ? m : m); }
template<class T, class M> auto e17_long(T &t, M m) { return t .* ((1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1) ? m : m); }
void e18(d::V v) { (void)v<:(1):>; }
void e18_long(d::V v) { (void)v<:(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1):>; }
void e19(d::W w) { (void)(w->*(1)); }
void e19_long(d::W w) { (void)(w->*(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)); }
struct P { int k; };
template struct U3<d::B>;
template struct U3_long<d::B>;
void inst(P &p) { (void)e17(p, &P::k); (void)e17_long(p, &P::k); }
void inst_call(d::S s) { (void)s.call(1L); (void)s.call_long(1L); }
