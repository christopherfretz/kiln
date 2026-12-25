// [class.friend]/9: a friend declaration of a class template that names a
// member template's specialization by a type that depends on nothing needs
// access in each specialization of its class, not only in the definition:
// `A<long>` is a friend of B, `A<char>` is not (clang 19/22 and GCC 13
// reject the same two; GCC 14/16.1 accept). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(clang): clang gives the same two errors in the other order, so its instantiation note is at the constructor's
//@ skip(gcc): GCC 14/16.1 do not check the access of a deduced member template specialization
//@ diag: 18:44 error "friend function 'm' is a private member of 'B'"
//@ diag: 19:21 note "in instantiation of template class 'A<char>' requested here"
//@ diag: 18:44 note "implicitly declared private here"
//@ diag: 18:62 error "friend function 'B' is a private member of 'B'"
//@ diag: 18:62 note "implicitly declared private here"
template<class> struct A;
class B { friend struct A<long>; template<class T> int m(T); template<class T> B(T); };
template<class T> struct A { friend int B::m(int); friend B::B(int); };
A<long> ok; A<char> bad;
