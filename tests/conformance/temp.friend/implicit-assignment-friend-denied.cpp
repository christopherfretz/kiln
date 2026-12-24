// [temp.friend]/1, [class.friend]/1: befriending the implicit copy or move
// assignment operator grants no access to the specialization of a member
// template with the same type (WP-6009). clang adds a note for the
// instantiation, kiln reports the access in the template; the -run sibling has
// a befriended specialization.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 16:76 error "'p' is a private member of 'ZA'"
//@ diag: 15:33 note "implicitly declared private here"
//@ diag: 19:71 error "'p' is a private member of 'ZB'"
//@ diag: 18:33 note "implicitly declared private here"
//@ diag: 22:79 error "'p' is a private member of 'ZC<C>'"
//@ diag: 21:51 note "implicitly declared private here"
struct A { template<class U> constexpr A& operator=(const U&) noexcept; };
class ZA { static constexpr int p = 5; friend constexpr A& A::operator=(const A&) noexcept; };
template<class U> constexpr A& A::operator=(const U&) noexcept { (void)ZA::p; return *this; }
struct B { template<class U> constexpr B& operator=(U&&) noexcept; };
class ZB { static constexpr int p = 5; friend constexpr B& B::operator=(B&&) noexcept; };
template<class U> constexpr B& B::operator=(U&&) noexcept { (void)ZB::p; return *this; }
struct C { template<class U> constexpr C& operator=(const U&) noexcept; };
template<class X> class ZC { static constexpr int p = 5; friend constexpr X& X::operator=(const X&) noexcept; };
template<class U> constexpr C& C::operator=(const U&) noexcept { (void)ZC<C>::p; return *this; }
void f(A& a, B& b, C& c) {
  a.operator=<A>(a);
  b.operator=<B>(static_cast<B&&>(b));
  c.operator=<C>(c);
}
