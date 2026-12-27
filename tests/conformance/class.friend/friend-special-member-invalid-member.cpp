// [class.friend]/9: a friend that names a constructor or destructor whose
// own declaration was rejected gets no error of its own; in particular none
// for access to a private member. WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(clang): clang drops the invalid members and compares the friends with the implicit ones, two more errors
//@ diag: 11:42 error "unknown type name 'undeclared'"
//@ diag: 11:58 error "unknown type name 'undeclared'"
//@ diag: 11:55 error "destructor cannot have any parameters"
class B { template<class T> B(T); B(int, undeclared); ~B(undeclared); };
struct E { friend B::~B(); friend B::B(int,int); };
