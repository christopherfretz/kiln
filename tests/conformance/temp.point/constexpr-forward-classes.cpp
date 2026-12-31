// [temp.inst]/5, [temp.expl.spec]: the class argument is templated
// in each case. A definition later in the unit cannot delay the check.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 9:58 error "implicit instantiation of undefined template 'A<int>'"
//@ diag: 9:58 error "invalid application of 'sizeof' to an incomplete type 'B<int>'"
//@ diag: 9:58 error "invalid application of 'sizeof' to an incomplete type 'C<int>::Member'"
//@ diag: 9:58 error "invalid application of 'sizeof' to an incomplete type 'O<int>::N'"
template<class T> constexpr void check() { static_assert(sizeof(T) > 0); }
template<class> struct A;
template<class> struct B {};
template<> struct B<int>;
template<class> struct C { struct Member; };
template<class> struct O { struct N; };
template<> struct O<int>::N;
void use_a() { check<A<int>>(); }
void use_b() { check<B<int>>(); }
void use_c() { check<C<int>::Member>(); }
void use_n() { check<O<int>::N>(); }
template<class> struct A {};
template<> struct B<int> {};
template<class T> struct C<T>::Member {};
template<> struct O<int>::N {};
