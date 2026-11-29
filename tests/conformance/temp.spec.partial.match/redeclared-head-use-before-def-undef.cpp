// [temp.spec.partial.match], [temp.inst]/2: instantiating a specialization
// between a satisfied forward declaration of a partial specialization and its
// definition matches the forward declaration and fails as an undefined template.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:9 error "implicit instantiation of undefined template 'P<long *>'"
//@ diag: 11:58 note "template is declared here"
char f(int);
template <class T> struct P { static constexpr int v = 0; };
template <class T> requires (sizeof(f(T())) == 1) struct P<T*>;
int x = sizeof(P<long*>);
long f(long);
template <class T> requires (sizeof(f(T())) == 1) struct P<T*> { static constexpr int v = 1; };
