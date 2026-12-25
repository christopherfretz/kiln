// [class.abstract]/3: a temporary that a member of an array element binds to
// is an object of its own, also where a parenthesized list initializes the
// member array (C++20): it is not what the mem-initializer makes (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 18:39 error "allocating an object of abstract class type 'const Z'"
//@ diag: 16:51 note "unimplemented pure virtual method 'f' in 'Z'"
//@ diag: 22:63 error "allocating an object of abstract class type 'const Z'"
//@ diag: 23:55 error "allocating an object of abstract class type 'const Z'"
//@ diag: 25:56 error "allocating an object of abstract class type 'Z'"
//@ diag: 26:57 error "allocating an object of abstract class type 'const Z'"
//@ diag: 28:59 error "allocating an object of abstract class type 'const Z'"
//@ diag: 19:64 error "allocating an object of abstract class type 'const Z'"
//@ diag: 20:16 note "in instantiation of member function 'Dependent<Agg>::Dependent' requested here"
struct Z { Z(int = 0); Z(const Z &); virtual void f() = 0; };
struct Agg { const Z &r; };
struct Array { Agg a[1]; Array() : a({1}) {} };
template <class T> struct Dependent { T a[1]; Dependent() : a({1}) {} };
Dependent<Agg> dependent;
struct Nested { Agg g; };
struct NestedAggregate { Nested a[1]; NestedAggregate() : a({{1}}) {} };
struct NestedArray { Agg a[1][1]; NestedArray() : a({{1}}) {} };
struct Rvalue { Z &&r; };
struct RvalueMember { Rvalue a[1]; RvalueMember() : a({1}) {} };
struct Union { union { Agg a[1]; int k; }; Union() : a({1}) {} };
struct Second { int i; const Z &r; };
struct SecondMember { Second a[1]; SecondMember() : a({1, 2}) {} };
