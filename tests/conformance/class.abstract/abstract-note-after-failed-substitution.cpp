// The first error about an abstract class names its pure virtual functions.
// A substitution failure before it is not an error and does not count
// (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 35:7 error "variable type 'Trait' is an abstract class"
//@ diag: 31:16 note "unimplemented pure virtual method 'f' in 'Trait'"
//@ diag: 42:13 error "variable type 'ByReference' is an abstract class"
//@ diag: 38:16 note "unimplemented pure virtual method 'f' in 'ByReference'"
//@ diag: 48:10 error "variable type 'Requires' is an abstract class"
//@ diag: 45:16 note "unimplemented pure virtual method 'f' in 'Requires'"
//@ diag: 54:5 error "variable type 'New' is an abstract class"
//@ diag: 51:16 note "unimplemented pure virtual method 'f' in 'New'"
//@ diag: 60:10 error "variable type 'Decltype' is an abstract class"
//@ diag: 57:16 note "unimplemented pure virtual method 'f' in 'Decltype'"
//@ diag: 66:7 error "variable type 'Array' is an abstract class"
//@ diag: 63:16 note "unimplemented pure virtual method 'f' in 'Array'"
//@ diag: 73:7 error "variable type 'Twice' is an abstract class"
//@ diag: 70:16 note "unimplemented pure virtual method 'f' in 'Twice'"
//@ diag: 74:7 error "variable type 'Twice' is an abstract class"
//@ skip(gcc): clang's diagnostics
template <class T> concept Creates = requires { T(); };
template <class T> concept News = requires { new T; };
template <class T, class = decltype(T())> constexpr bool deduces(int) { return true; }
template <class T> constexpr bool deduces(...) { return false; }
template <class T> constexpr bool arrays(T (*)[2]) { return true; }
template <class T> constexpr bool arrays(...) { return false; }

struct Trait {
  virtual void f() = 0;
};
struct ToTrait { operator Trait() noexcept; };
static_assert(!__is_nothrow_assignable(Trait &, ToTrait));
Trait trait;

struct ByReference {
  virtual void f() = 0;
};
struct ToByReference { operator ByReference() noexcept; };
static_assert(!__is_constructible(const ByReference &, ToByReference));
ByReference by_reference;

struct Requires {
  virtual void f() = 0;
};
static_assert(!Creates<Requires>);
Requires required;

struct New {
  virtual void f() = 0;
};
static_assert(!News<New>);
New created;

struct Decltype {
  virtual void f() = 0;
};
static_assert(!deduces<Decltype>(0));
Decltype deduced;

struct Array {
  virtual void f() = 0;
};
static_assert(!arrays<Array>(nullptr));
Array array;

// Only the first error has the note.
struct Twice {
  virtual void f() = 0;
};
static_assert(!Creates<Twice>);
Twice first;
Twice second;
