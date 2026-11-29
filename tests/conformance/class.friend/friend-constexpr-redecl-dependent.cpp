// [dcl.constexpr]/1: if any declaration of a function or function template has
// a constexpr or consteval specifier, all its declarations shall contain the
// same specifier. Covers friend declarations naming non-dependent and dependent
// special members (constructors, destructors, conversions, constructor
// templates) and function template specializations (WP-3732).
// clang 19 skips dependent special-member friends and friend function template
// specializations; GCC 16 skips friend special-member constexpr mismatches.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(clang): clang 19 skips dependent special-member and template-specialization friend constexpr mismatches
//@ skip(gcc): GCC 16 does not compare friend special-member constexpr specifiers
//@ diag: 53:25 error "constexpr declaration of 'g' follows non-constexpr declaration"
//@ diag: 33:25 note "previous declaration is here"
//@ diag: 54:25 error "consteval declaration of 'cf' follows constexpr declaration"
//@ diag: 34:35 note "previous declaration is here"
//@ diag: 60:29 error "constexpr declaration of 'X' follows non-constexpr declaration"
//@ diag: 82:8 note "in instantiation of template class 'S<int>' requested here"
//@ diag: 39:5 note "previous declaration is here"
//@ diag: 61:29 error "consteval declaration of 'X' follows constexpr declaration"
//@ diag: 40:15 note "previous declaration is here"
//@ diag: 62:19 error "non-constexpr declaration of 'X' follows constexpr declaration"
//@ diag: 41:15 note "previous declaration is here"
//@ diag: 63:29 error "constexpr declaration of '~X' follows non-constexpr declaration"
//@ diag: 42:5 note "previous declaration is here"
//@ diag: 64:29 error "constexpr declaration of 'operator int' follows non-constexpr declaration"
//@ diag: 43:5 note "previous declaration is here"
//@ diag: 65:48 error "constexpr declaration of 'X' follows non-constexpr declaration"
//@ diag: 44:24 note "previous declaration is here"
//@ diag: 66:25 error "constexpr declaration of 'g' follows non-constexpr declaration"
//@ diag: 33:25 note "previous declaration is here"

template <class U> void g(U);
template <class U> constexpr void cf(U);
template <class U> consteval void ce(U);

template <class T> struct A {
  struct X {
    X(int);
    constexpr X(double);
    constexpr X(long);
    ~X();
    operator int();
    template <class U> X(U, int);
    constexpr X(char);
    consteval X(short);
    constexpr operator long();
    template <class U> constexpr X(U, double);
  };
};

struct NonDep {
  friend constexpr void g<int>(int);
  friend consteval void cf<int>(int);
  friend constexpr void cf<double>(double); // valid
  friend consteval void ce<int>(int);       // valid
};

template <class T> struct S {
  friend constexpr A<T>::X::X(int);
  friend consteval A<T>::X::X(double);
  friend A<T>::X::X(long);
  friend constexpr A<T>::X::~X();
  friend constexpr A<T>::X::operator int();
  template <class U> friend constexpr A<T>::X::X(U, int);
  friend constexpr void g<T>(T);
};

// Valid: every friend's constexpr/consteval specifier matches the target.
template <class T> struct Ok {
  friend constexpr A<T>::X::X(char);
  friend consteval A<T>::X::X(short);
  friend constexpr A<T>::X::operator long();
  template <class U> friend constexpr A<T>::X::X(U, double);
  friend constexpr void cf<T>(T);
  friend consteval void ce<T>(T);
  friend A<T>::X::X(int);
  friend A<T>::X::~X();
  friend A<T>::X::operator int();
};

S<int> bad;
Ok<int> good;
