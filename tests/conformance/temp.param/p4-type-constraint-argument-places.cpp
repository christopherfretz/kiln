// [temp.param]/4, [dcl.spec.auto]/2, [expr.prim.req.compound]: a constant
// that does not convert is an error, once, wherever a type-constraint is
// written: a placeholder, a lambda, the head of a class template, a partial
// specialization, a member template, a return-type-requirement.
// One that depends on a template parameter is not checked at the
// declaration. clang 19 and 22 agree (WP-6030).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 21:20 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 22:13 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 23:20 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 24:21 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 27:13 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 29:13 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 31:15 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 36:14 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
template <class T, char N> concept C = sizeof(T) >= N;

// Placeholders.
void abbreviated(C<300> auto);
template <C<300> auto V> void value();
auto lambda = []<C<300> T>(T) {};
auto generic = [](C<300> auto) {};

// Class templates, their members and specializations.
template <C<300> T> struct Class;
template <class T, class U> struct Partial;
template <C<300> T> struct Partial<T, int>;
struct Member {
  template <C<300> T> void member(T);
};

// A return-type-requirement.
template <class T> concept Compound = requires(T t) {
  { t } -> C<300>;
};

// The constant depends on a template parameter: not checked here.
template <int N, C<N * 300> T> void dependent(T);
