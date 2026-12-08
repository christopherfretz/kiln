// [temp.explicit]/2, [dcl.meaning.general]/2: an explicit instantiation of a
// namespace-scope function or variable template qualified with its enclosing
// namespace or `::` does not emit `-Wextra-qualification`, whereas an
// explicit specialization with the same extra qualification still does.
//@ expect: compile-ok
//@ strict-diags
//@ std: c++20
//@ diag: 21:23 warning "extra qualification on member 'f'"
//@ diag: 22:22 warning "extra qualification on member 'v'"
//@ diag: 27:20 warning "extra qualification on member 'g'"

namespace N {
  template <class T> void f(T) {}
  template <class T> int v = 0;

  template void N::f<int>(int);
  extern template void N::f<long>(long);
  template int N::v<int>;
  extern template int N::v<long>;

  template <> void N::f<short>(short) {}
  template <> int N::v<short> = 1;
}

template <class T> void g(T) {}
template void ::g<int>(int);
template <> void ::g<short>(short) {}
