// [class.abstract]/3: what the initializer of a member instantiates (a function
// for its deduced return type, a noexcept-specifier, a class) is not the
// member: each object of the abstract class in it is an error. kiln was silent
// (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 15:67 error "allocating an object of abstract class type 'A'"
//@ diag: 16:77 error "allocating an object of abstract class type 'const A'"
//@ diag: 17:71 error "allocating an object of abstract class type 'const A'"
//@ diag: 18:78 error "allocating an object of abstract class type 'A'"
//@ diag: 19:57 error "allocating an object of abstract class type 'A'"
struct A { constexpr A(int) noexcept {} constexpr A(int, int) noexcept {} virtual void f() = 0; };
void takes(const A &);

template <class T> struct Deduced { operator auto() const { (void)A(T(1)); return 1; } };
template <class T> struct DeducedRef { operator auto() const { const A &a = T(1); return 1; } };
template <class T> struct DeducedCall { operator auto() const { takes(T(1)); return 1; } };
struct Specified { template <class T> operator T &() const noexcept(noexcept(A(T(1)))); };
template <class T> struct Completed { enum { v = sizeof(A(T(1))) }; operator int() const; };
struct Instantiated {
  int m;
  Instantiated(Deduced<int> x) : m(x) {}
  Instantiated(DeducedRef<int> x) : m(x) {}
  Instantiated(DeducedCall<int> x) : m(x) {}
  Instantiated(Specified x) : m(x) {}
  Instantiated(Completed<int> &x) : m(x) {}
};
