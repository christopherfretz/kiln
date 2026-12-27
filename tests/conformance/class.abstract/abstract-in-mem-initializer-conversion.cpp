// [class.abstract]/3, [temp.deduct.general]/8: while a mem-initializer
// converts its operand, an object of an abstract class is an error as anywhere
// else, so a conversion function template that needs one is no candidate. For
// a scalar, a reference and an element of a braced aggregate kiln let it pass
// (WP-5869); abstract-in-mem-initializer-run.cpp has the valid programs.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 49:22 error "no viable conversion from 'ByCast' to 'int'"
//@ diag: 41:63 note "candidate template ignored: substitution failure [with T = int]: allocating an object of abstract class type 'A'"
//@ diag: 50:28 error "no viable conversion from 'ByStaticCast' to 'int'"
//@ diag: 42:90 note "candidate template ignored: substitution failure [with T = int]: allocating an object of abstract class type 'const A'"
//@ diag: 51:22 error "no viable conversion from 'ByCall' to 'int'"
//@ diag: 43:73 note "candidate template ignored: constraints not satisfied [with T = int]"
//@ diag: 43:67 note "because 'takes(t)' would be invalid: allocating an object of abstract class type 'const A'"
//@ diag: 52:26 error "no viable conversion from 'ByRequires' to 'int'"
//@ diag: 44:73 note "candidate template ignored: constraints not satisfied [with T = int]"
//@ diag: 44:65 note "because 'A(t)' would be invalid: allocating an object of abstract class type 'A'"
//@ diag: 53:25 error "no viable conversion from 'ByConcept' to 'int'"
//@ diag: 46:57 note "candidate template ignored: constraints not satisfied [with T = int]"
//@ diag: 46:48 note "because 'int' does not satisfy 'Makes'"
//@ diag: 45:75 note "because 'static_cast<const A &>(t)' would be invalid: allocating an object of abstract class type 'const A'"
//@ diag: 58:33 error "no viable conversion from 'ByCast' to 'int'"
//@ diag: 41:63 note "candidate template ignored: substitution failure [with T = int]: allocating an object of abstract class type 'A'"
//@ diag: 59:45 error "no viable conversion from 'ByStaticCast' to 'int'"
//@ diag: 42:90 note "candidate template ignored: substitution failure [with T = int]: allocating an object of abstract class type 'const A'"
//@ diag: 60:33 error "no viable conversion from 'ByCall' to 'int'"
//@ diag: 43:73 note "candidate template ignored: constraints not satisfied [with T = int]"
//@ diag: 43:67 note "because 'takes(t)' would be invalid: allocating an object of abstract class type 'const A'"
//@ diag: 66:27 error "no viable conversion from 'ByCast' to 'int'"
//@ diag: 41:63 note "candidate template ignored: substitution failure [with T = int]: allocating an object of abstract class type 'A'"
//@ diag: 67:33 error "no viable conversion from 'ByStaticCast' to 'int'"
//@ diag: 42:90 note "candidate template ignored: substitution failure [with T = int]: allocating an object of abstract class type 'const A'"
//@ diag: 68:29 error "no viable conversion from 'ByCall' to 'int'"
//@ diag: 43:73 note "candidate template ignored: constraints not satisfied [with T = int]"
//@ diag: 43:67 note "because 'takes(t)' would be invalid: allocating an object of abstract class type 'const A'"
struct A { constexpr A(int) noexcept {} constexpr A(int, int) noexcept {} virtual void f() = 0; };
void takes(const A &);

// Conversion function templates that need an object of A: no conversion.
struct ByCast { template <class T, class = decltype(A(T(1)))> operator T &() const; };
struct ByStaticCast { template <class T, class = decltype(static_cast<const A &>(T(1)))> operator T &() const; };
struct ByCall { template <class T> requires requires(T t) { takes(t); } operator T &() const; };
struct ByRequires { template <class T> requires requires(T t) { A(t); } operator T &() const; };
template <class T> concept Makes = requires(T t) { static_cast<const A &>(t); };
struct ByConcept { template <class T> requires Makes<T> operator T &() const; };
struct Scalar {
  int a, b, c, d, e;
  Scalar(ByCast x) : a(x) {}
  Scalar(ByStaticCast x) : b(x) {}
  Scalar(ByCall x) : c(x) {}
  Scalar(ByRequires x) : d(x) {}
  Scalar(ByConcept x) : e{x} {}
};
struct Reference {
  int &a;
  int &b;
  Reference(ByCast x, int &i) : a(x), b(i) {}
  Reference(ByStaticCast x, int &i) : a(i), b(x) {}
  Reference(ByCall x, int &i) : a(x), b(i) {}
};
struct Pair { int i, j; };
struct Braced : Pair {
  int a[2];
  Pair p;
  Braced(ByCast x) : Pair{x, 1}, a{}, p{} {}
  Braced(ByStaticCast x) : a{1, x}, p{} {}
  Braced(ByCall x) : a{}, p{x, 1} {}
};
