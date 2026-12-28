// The class of the operand itself is completed for its conversion functions:
// the note stands where the operand begins, at `e`, not at the member's name
// (class-completed-by-conversion-note.cpp has the class it is converted to).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 11:19 error "type 'bool' cannot be used prior to '::' because it has no members"
//@ diag: 19:7 note "in instantiation of template class 'K<bool>' requested here"
//@ diag: 11:19 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 21:11 note "in instantiation of template class 'K<int>' requested here"
template <class T> struct K {
  void m(typename T::none);
  operator T() const;
};
struct E {
  K<bool> &f();
  K<int> &g();
} e;
void h() {
  if (e.f()) {}
}
int &&r = e.g();
