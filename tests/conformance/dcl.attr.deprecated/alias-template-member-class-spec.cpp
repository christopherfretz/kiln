// [dcl.attr.deprecated]/4, [temp.alias] (WP-4890):
// non-deprecated alias templates naming a deprecated member class template
// specialization S::C<...> suppress delayed deprecation diagnostics at
// namespace scope, in a non-template class, and in a class template (including
// class-template instantiation and non-dependent uses), while dependent uses
// and a non-template alias control still warn.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ diag: 23:19 warning "'C<int>' is deprecated: c"
//@ diag: 46:3 note "in instantiation of template type alias 'XD' requested here"
//@ diag: 19:39 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 28:21 warning "'C<int>' is deprecated: c"
//@ diag: 47:6 note "in instantiation of template type alias 'XD' requested here"
//@ diag: 19:39 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 38:18 warning "'C<int>' is deprecated: c"
//@ diag: 19:39 note "'C<int>' has been explicitly marked deprecated here"

struct S { template<class U> struct [[deprecated("c")]] C {}; };

// Namespace-scope alias templates.
template<class T> using X = S::C<int>;
template<class T> using XD = S::C<T>;

// Member alias templates of a non-template class.
struct M {
  template<class T> using X = S::C<int>;
  template<class T> using XD = S::C<T>;
};

// Member alias templates of a class template.
template<class W> struct MT {
  template<class T> using X = S::C<int>;
  template<class T> using XD = S::C<T>;
};

// Non-template alias control warns at definition.
using Plain = S::C<int>;

MT<int> mt_obj;

void use_aliases() {
  X<int> a;
  M::X<int> b;
  MT<int>::X<int> c;
  XD<int> d;
  M::XD<int> e;
  (void)a; (void)b; (void)c; (void)d; (void)e;
}
