// [temp.explicit]/2, [temp.names]/5, [dcl.meaning.general]/2: an explicit
// instantiation of a namespace-scope function or variable template qualified
// with its enclosing namespace or `::` (with or without `template`) emits
// neither `-Wextra-qualification` nor `-Wtemplate-in-declaration-name`,
// whereas an explicit specialization with the same qualification still emits
// `-Wextra-qualification`.
//@ expect: compile-ok
//@ strict-diags
//@ std: c++20
//@ diag: 25:21 warning "extra qualification on member 'f'"
//@ diag: 26:20 warning "extra qualification on member 'v'"
//@ diag: 32:20 warning "extra qualification on member 'g'"

namespace N {
template <class T> void f(T) {}
template <class T> int v = 0;

template void N::f<int>(int);
extern template void N::f<long>(long);
template int N::v<int>;
extern template int N::v<long>;
template void N::template f<short>(short);
template int N::template v<short>;

template <> void N::f<char>(char) {}
template <> int N::v<char> = 1;
} // namespace N

template <class T> void g(T) {}
template void ::g<int>(int);
template void ::template g<long>(long);
template <> void ::g<char>(char) {}
