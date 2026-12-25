// [temp.param]/4, [temp.arg.nontype], [temp.arg.template]: more forms of an
// argument of a type-constraint that is checked where it is written: a
// braced constant that depends on nothing, a cv-qualified specialization
// for a template template parameter, a constant after a pack expansion, and
// a constant that is none. After the error the parameter is unconstrained,
// so a call is no second one (WP-6030). clang 19 and 22 give these errors.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 24:13 warning "braces around scalar initializer"
//@ diag: 24:14 error "constant expression evaluates to 300 which cannot be narrowed to type 'char'"
//@ diag: 24:14 note "insert an explicit cast to silence this issue"
//@ diag: 29:16 error "template argument for template template parameter must be a class template or type alias template"
//@ diag: 33:29 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 37:17 error "non-type template argument is not a constant expression"
//@ diag: 37:17 note "function parameter 'p' with unknown value cannot be used in a constant expression"
//@ diag: 36:23 note "declared here"
template <class T, int N> concept S = sizeof(T) >= N;
template <class T, char N> concept C = true;
template <class T, template <class> class X> concept Tt = true;
template <class T, class U, char... N> concept Pack = true;

template <class T> struct Value { static constexpr int big = 300; };
template <C<{Value<int>::big}> T> int braced(T);

template <class T> struct Holder;
template <> struct Holder<int> {
  template <Tt<Holder> U> int injected(U);
  template <Tt<Holder const> U> int qualified(U);
};

template <int... I> struct Expansion {
  template <Pack<int, I..., 300> T> int after(T);
};

int unconstrained(int p) {
  auto l = [](S<p> auto) { return 1; };
  return l(1);
}
