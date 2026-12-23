// [temp.names]/5: concrete class objects reached directly or through
// pointers, arrays, or overloaded `operator->` diagnose non-template names
// after `.template` / `->template` (at parse time and instantiation), while
// inherited template injected-class-names, enclosing template names, and
// ambiguous class lookups follow clang 19 and 22 (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 47:40 error "'old' following the 'template' keyword does not refer to a template"
//@ diag: 35:11 note "declared as a non-template here"
//@ diag: 47:43 error "expected ';' after return statement"
//@ diag: 48:33 error "'old' following the 'template' keyword does not refer to a template"
//@ diag: 35:11 note "declared as a non-template here"
//@ diag: 48:36 error "expected ';' after return statement"
//@ diag: 49:40 error "'Nest' following the 'template' keyword does not refer to a template"
//@ diag: 39:10 note "declared as a non-template here"
//@ diag: 49:44 error "expected ';' after return statement"
//@ diag: 54:41 error "'Nest' following the 'template' keyword does not refer to a template"
//@ diag: 39:10 note "declared as a non-template here"
//@ diag: 58:39 error "cannot refer to type member 'Tb' in 'A3' with '.'"
//@ diag: 56:24 note "member 'Tb' declared here"
//@ diag: 62:35 error "no member named 'Inj' in 'A4'"
//@ diag: 65:35 error "no member named 'Inj' in 'A4'"
//@ diag: 70:38 error "excess elements in struct initializer"
//@ diag: 70:56 error "'r8' following the 'template' keyword does not refer to a template"
//@ diag: 69:5 note "declared as a non-template here"
//@ diag: 75:41 error "member 'f' found in multiple base classes of different types"
//@ diag: 72:19 note "member found by ambiguous name lookup"
//@ diag: 73:19 note "member found by ambiguous name lookup"
//@ diag: 51:60 error "'Nest' following the 'template' keyword does not refer to a template"
//@ diag: 52:29 note "in instantiation of function template specialization 'inst_nest<S>' requested here"
//@ diag: 39:10 note "declared as a non-template here"

namespace old {
template<class> struct X { static int k(); };
}
struct S : old::X<int> {
  struct Nest { static int z; };
};
template<class T> struct uptr {
  T* operator->() const;
  T& operator*() const;
};
S arr[2];

int a3(uptr<S> s) { return s->template old::X<int>::k(); }
int a4() { return arr->template old::X<int>::k(); }
int a5(uptr<S> s) { return s->template Nest::z; }

template<class T> int inst_nest(T* p) { return p->template Nest<int>(1); }
int use_inst(S* s) { return inst_nest(s); }

int cls_nest(S* s) { return s->template Nest<int>(); }

template<class> struct Tb {};
struct A3 : Tb<int> {};
int cls_icn(A3 c) { return c.template Tb<int>(1); }

struct A4 {};
template<class T> struct Inj {
  int g(A4 a) { return a.template Inj<int>(1); }
};
template<> struct Inj<char> {
  int g(A4 a) { return a.template Inj<int>(1); }
};

struct A8 {};
int r8(int);
int err_base_non_tmpl(A8 c) { return A8(1, 2).template r8<int>(1); }

struct AmbA { int f(); };
struct AmbB { int f(); };
struct AmbC : AmbA, AmbB {};
int cls_amb(AmbC c) { return c.template f<int>(); }
