// [class.friend]/1, [class.access]/6: a template beside a befriended function
// that is no template is not that function (WP-6009). Its uses of private
// members are reported in each instantiation, with clang's note, also in one
// with the befriended function's types; the -ok sibling is never instantiated.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 25:66 error "'p' is a private member of 'ZA'"
//@ diag: 26:18 note "in instantiation of function template specialization 'A::operator=<A>' requested here"
//@ diag: 24:33 note "implicitly declared private here"
//@ diag: 29:44 error "'p' is a private member of 'ZF'"
//@ diag: 30:24 note "in instantiation of function template specialization 'F::f<long>' requested here"
//@ diag: 28:33 note "implicitly declared private here"
//@ diag: 29:44 error "'p' is a private member of 'ZF'"
//@ diag: 30:34 note "in instantiation of function template specialization 'F::f<int>' requested here"
//@ diag: 28:33 note "implicitly declared private here"
//@ diag: 34:45 error "'p' is a private member of 'ZN'"
//@ diag: 35:18 note "in instantiation of function template specialization 'free1<long>' requested here"
//@ diag: 33:33 note "implicitly declared private here"
//@ diag: 39:47 error "'p' is a private member of 'ZC'"
//@ diag: 40:29 note "in instantiation of member function 'C<int>::f' requested here"
//@ diag: 38:33 note "implicitly declared private here"
struct A { template<class U> A& operator=(const U&) noexcept; A& operator=(const A&); };
class ZA { static constexpr int p = 5; friend A& A::operator=(const A&); };
template<class U> A& A::operator=(const U&) noexcept { (void)ZA::p; return *this; }
void a(A& x) { x.operator=<A>(x); }
struct F { template<class U> int f(U); int f(int); };
class ZF { static constexpr int p = 5; friend int F::f(int); };
template<class U> int F::f(U) { return ZF::p; }
int b(F& x) { return x.f(1L) + x.f<int>(1); }
template<class U> int free1(U);
int free1(int);
class ZN { static constexpr int p = 5; friend int free1(int); };
template<class U> int free1(U) { return ZN::p; }
int c() { return free1(1L); }
template<class T> struct C { int f(T); };
struct D { int f(int); };
class ZC { static constexpr int p = 5; friend int D::f(int); };
template<class T> int C<T>::f(T) { return ZC::p; }
int d(C<int>& x) { return x.f(1); }
