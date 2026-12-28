// [dcl.type.elab]/3, [temp.inst]: a local enumeration or variable whose
// declaration also first declares a class (`struct Q *` in the enum-base or
// the initializer) is still instantiated and checked: only the reference to
// `struct Q` is not a declaration of its own. Found by review (WP-5596).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 10:48 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 11 error "is an invalid underlying type"
//@ diag: 12:30 error "'auto' deduced as"
template<class T> void f() { enum E : decltype(T::x, sizeof(struct Q *)); }
template<class T> void g() { enum E : decltype(T{} * sizeof(struct Q *)); }
template<class T> void h() { auto a = sizeof(struct Q *), b = T(); }
int main() {
  f<int>();
  g<double>();
  h<int>();
}
