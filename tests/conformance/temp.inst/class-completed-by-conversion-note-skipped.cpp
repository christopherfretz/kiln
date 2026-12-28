// The note about the contexts a backtrace leaves out stands where the first
// of them is. Overload resolution completes each class here to convert an
// operand, so that place is the operand's (class-completed-by-conversion-note.cpp).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 24:51 error "static assertion failed due to requirement 'sizeof(int) == 0'"
//@ diag: 22:23 note "in instantiation of template class 'R<int, 0>' requested here"
//@ diag: 22:23 note "in instantiation of template class 'R<int, 1>' requested here"
//@ diag: 22:23 note "in instantiation of template class 'R<int, 2>' requested here"
//@ diag: 22:23 note "in instantiation of template class 'R<int, 3>' requested here"
//@ diag: 22:23 note "in instantiation of template class 'R<int, 4>' requested here"
//@ diag: 22:23 note "(skipping 11 contexts in backtrace; use -ftemplate-backtrace-limit=0 to see all)"
//@ diag: 22:23 note "in instantiation of template class 'R<int, 16>' requested here"
//@ diag: 22:23 note "in instantiation of template class 'R<int, 17>' requested here"
//@ diag: 22:23 note "in instantiation of template class 'R<int, 18>' requested here"
//@ diag: 22:23 note "in instantiation of template class 'R<int, 19>' requested here"
//@ diag: 27:11 note "in instantiation of template class 'R<int, 20>' requested here"
//@ diag: 24:61 note "expression evaluates to '4 == 0'"
template <class T, int N> struct R {
  static int g(...);
  static int g(const R<T, N - 1> &);
  enum { z = sizeof(g(1)) };
};
template <class T> struct R<T, 0> { static_assert(sizeof(T) == 0); };
int t(...);
int t(const R<int, 20> &);
int x = t(3);
