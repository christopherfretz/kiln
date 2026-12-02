// Per-specialization entries (spec/ast.md §18.9.2, §18.9.4, WP-3920):
// the dependent names of a deduced placeholder's type-constraint
// (`C<typename T::X> auto`) are checked once the instantiation knows the
// arguments ([dcl.type.auto.deduct]/2, [temp.inst]/17): a variable in a
// function template's body (keyed by the function template
// specialization), a function template's deduced return type (keyed by
// the specialization) and a variable template's declared type (keyed by
// the variable template specialization) keep the constraint's written
// arguments, whose substitution records the row. A generic lambda's
// constrained parameter in a template is an associated constraint of its
// call operator ([temp.param]/5): keyed by the call operator. Templates
// never instantiated record nothing.
//@ written-refs: inst-placeholder-constraint.refs
//@ std: c++20
struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class T, class U> concept C = sizeof(U) > 0;
template <class T> int f() { C<typename T::X> auto v = 0; return v; }
int f_ = f<n::S>();
template <class T> C<typename T::X> auto g() { return 0; }
int g_ = g<n::S>();
template <class T> C<typename T::X> auto vt = 0;
int vt_ = vt<n::S>;
template <class T> int h() { auto l = [](C<typename T::X> auto p) { return p; }; return l(1); }
int h_ = h<n::S>();
template <class T> int f_unused() { C<typename T::X> auto v = 0; return v; }
template <class T> C<typename T::X> auto g_unused() { return 0; }
template <class T> C<typename T::X> auto vt_unused = 0;
template <class T> int h_unused() { auto l = [](C<typename T::X> auto p) { return p; }; return l(1); }
template <class T> int ptr() { int i = 0; C<typename T::X> auto *p = &i; return *p; }
int ptr_ = ptr<n::S>();
