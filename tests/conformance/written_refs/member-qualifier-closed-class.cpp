// The rows (spec/ast.md §18.9.1) of a member named with a qualifier whose object is
// of a class declared in a template that no instantiation can change: the first
// name of the qualifier is not looked up again (spec/sema-templates.md, "The first
// name of a member access's qualifier"), and the member's row names the member. It
// is `(dependent)` with an open set only where another class can be the object's
// (WP-5792).
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: member-qualifier-closed-class.refs
struct B1 { int m(); };
namespace N { using B = B1; }
// An unnamed member class has no explicit specialization.
template <class T> struct C {
  struct : B1 {} u;
  int f() { return u.N::B::m(); }
};
// The same inside a member class: `In` encloses the access.
template <class T> struct O {
  struct In {
    struct : B1 {} u;
    int f() { return u.N::B::m(); }
  };
};
// Nor has one of a local class; `l.f` is of dependent type all the same (WP-6021).
template <class T> int member_of_local(T) {
  struct L { struct F : B1 {}; F f; };
  L l;
  return l.f.N::B::m();
}
// A named member class has.
template <class T> struct D {
  struct F : B1 {};
  int f(F &x) { return x.N::B::m(); }
};
int a = C<int>{}.f() + O<int>::In{}.f() + member_of_local(1);
int b(D<int> &d, D<int>::F &x) { return d.f(x); }
// An object of type `T`, or of what an `operator->` returns: a row for the first
// name only in a specialization whose class names something else with it.
struct Same : B1 {};
struct B2 { int m(); };
struct Other : B2 { using B1 = B2; };
template <class T> struct SP { T *p; T *operator->() const { return p; } };
template <class T> int arrow(SP<T> l) { return l->B1::m(); }
template <class T> int object(T t) { return t.B1::m(); }
int c = arrow(SP<Same>()) + object(Same()) + arrow(SP<Other>()) + object(Other());
// The same when `l` is of a member class, whose own answer says nothing here.
template <class T> struct M {
  struct P { T *p; T *operator->() const { return p; } };
  int arrow(P l) { return l->B1::m(); }
};
int d = M<Same>{}.arrow({}) + M<Other>{}.arrow({});
