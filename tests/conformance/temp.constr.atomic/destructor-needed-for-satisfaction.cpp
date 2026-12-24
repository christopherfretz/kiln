// [expr.const]/21, [temp.inst]/8: the destructor of a temporary of a constraint
// is instantiated because the satisfaction needs it, and the error in it says
// so (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 14:20 error "static assertion failed due to requirement 'sizeof(int) == 99'"
//@ diag: 17:66 note "in instantiation of member function 'D<int>::~D' requested here"
//@ diag: 17:66 note "while substituting template arguments into constraint expression here"
//@ diag: 14:30 note "expression evaluates to '4 == 99'"
template <class T> struct D {
  int x = 1;
  constexpr D() {}
  constexpr ~D() {
     static_assert(sizeof(T) == 99);
  }
};
template <class T> bool g() { return requires (int i) { requires D<int>().x == 1; }; }
bool d = g<int>();
