// [class.abstract]/3, [class.base.init]/7: a mem-initializer makes the member,
// the base or the object itself. Any other object of an abstract class is an
// error, as is the temporary a reference member would bind to: one error, for
// the class, not for the lifetime (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 30:15 error "allocating an object of abstract class type 'const A'"
//@ diag: 24:88 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 31:16 error "allocating an object of abstract class type 'const A'"
//@ diag: 32:21 error "allocating an object of abstract class type 'const A'"
//@ diag: 34:47 error "allocating an object of abstract class type 'A'"
//@ diag: 35:57 error "allocating an object of abstract class type 'const A'"
//@ diag: 36:60 error "allocating an object of abstract class type 'const A'"
//@ diag: 37:31 error "allocating an object of abstract class type 'const A'"
//@ diag: 38:34 error "allocating an object of abstract class type 'const A'"
//@ diag: 46:24 error "allocating an object of abstract class type 'const Self'"
//@ diag: 43:64 note "unimplemented pure virtual method 'f' in 'Self'"
//@ diag: 47:29 error "allocating an object of abstract class type 'const Self'"
//@ diag: 53:43 error "allocating an object of abstract class type 'const SelfDelegating'"
//@ diag: 54:16 note "unimplemented pure virtual method 'f' in 'SelfDelegating'"
//@ diag: 39:67 error "allocating an object of abstract class type 'const A'"
//@ diag: 40:14 note "in instantiation of member function 'Dependent<A>::Dependent' requested here"
struct A { constexpr A(int) noexcept {} constexpr A(int, int) noexcept {} virtual void f() = 0; };

// A temporary bound to the member: one error, for the class.
struct Aggregate { const A &r; };
struct Bound {
  const A &r;
  Bound() : r(1) {}
  Bound(int) : r{1} {}
  Bound(int, int) : r{1, 2} {}
};
struct BoundRvalue { A &&r; BoundRvalue() : r(1) {} };
struct BoundInMember { Aggregate a; BoundInMember() : a{1} {} };
struct BoundInBase : Aggregate { BoundInBase() : Aggregate{1} {} };
struct Default { const A &r = 1; Default() {} };
struct DefaultBraced { const A &r{1}; DefaultBraced() {} };
template <class T> struct Dependent { const T &r; Dependent() : r(1) {} };
Dependent<A> dependent;

// The class of the base itself: what an argument makes is not the base.
struct Self { Self(int); Self(const Self &, int); virtual void f() = 0; };
struct SelfBase : Self {
  SelfBase() : Self(1) {}
  SelfBase(int) : Self({1}, 2) {}
  SelfBase(int, int) : Self{1, 2} {}
};
struct SelfDelegating {
  SelfDelegating(int);
  SelfDelegating(const SelfDelegating &, int);
  SelfDelegating(char) : SelfDelegating(1) {}
  SelfDelegating(char *) : SelfDelegating({1}, 2) {}
  virtual void f() = 0;
};
