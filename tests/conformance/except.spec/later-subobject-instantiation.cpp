// [except.spec]/13, [class.inhctor.init]: a potentially throwing first
// subobject does not suppress instantiation of later members' exception
// specifications or default member initializers. Each negative case has
// its own template so no previous instantiation can mask a missing visit.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 16:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 22:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 31:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 37:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 46:11 error "type 'int' cannot be used prior to '::' because it has no members"
struct Root { Root(int) noexcept {} };
struct Risky { Risky() noexcept(false) {} };

namespace defaulted {
template<class T> struct X { X() noexcept(T::value) {} };
struct E : Risky { E() = default; X<int> x; };
bool c = noexcept(E());
}

namespace nested {
template<class T> struct X { X() noexcept(T::value) {} };
void f() {
  struct M { M() = default; Risky r; X<int> x; };
  struct D : Root { using Root::Root; M m; };
  bool c = noexcept(D(1));
}
}

namespace inherited {
template<class T> struct X { X() noexcept(T::value) {} };
struct E : Risky, Root { using Root::Root; X<int> x; };
bool c = noexcept(E(1));
}

namespace local {
template<class T> struct X { X() noexcept(T::value) {} };
void f() {
  struct E : Risky, Root { using Root::Root; X<int> x; };
  bool c = noexcept(E(1));
}
}

template<class T> struct D : Risky, Root {
  using Root::Root;
  int m = T::value;
};
bool a = noexcept(D<int>(1));

template<class T> void valid_local() {
  struct E : Risky, Root {
    using Root::Root;
    int m = sizeof(T);
  };
  static_assert(!noexcept(E(1)));
}
template void valid_local<int>();
