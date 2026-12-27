// Overload resolution completes a specialization of std::initializer_list to
// convert a braced list to it: the note names the list
// (class-completed-by-conversion-note.cpp has the other classes).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:19 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 17:11 note "in instantiation of template class 'std::initializer_list<int>' requested here"
namespace std {
template <class E> class initializer_list {
  const E *first;
  decltype(sizeof(0)) count;
  void m(typename E::none);
};
}
int t(std::initializer_list<int>);
int t(...);
int x = t({1});
