// [temp.deduct.call]/1, [temp.arg.explicit]/7: an argument for the pack of
// a non-deduced context (p1-non-deduced-pack-conversion.cpp) is converted to
// the substituted element type, so the function type is formed first and an
// error in it outside the immediate context is a hard error, although the
// argument does not convert and `f(...)` is viable. Clang and g++ agree. Only
// a pattern without template parameters is checked before
// (p1-non-deduced-pack-type-not-formed.cpp). The number of arguments is not
// checked before if a default argument comes before the pack.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 29:17 error "static assertion failed due to requirement 'sizeof(List<char>) == 0'"
//@ diag: 32:32 note "in instantiation of template class 'Hard<List<char>>' requested here"
//@ diag: 34:9 note "while substituting deduced template arguments into function template 'f' [with P = <char>]"
//@ diag: 29:27 note "expression evaluates to '1 == 0'"
//@ diag: 29:17 error "static assertion failed due to requirement 'sizeof(List<short>) == 0'"
//@ diag: 32:32 note "in instantiation of template class 'Hard<List<short>>' requested here"
//@ diag: 35:9 note "while substituting deduced template arguments into function template 'f' [with P = <short>]"
//@ diag: 29:27 note "expression evaluates to '1 == 0'"
//@ diag: 29:17 error "static assertion failed due to requirement 'sizeof(List<long>) == 0'"
//@ diag: 37:10 note "in instantiation of template class 'Hard<List<long>>' requested here"
//@ diag: 39:9 note "while substituting deduced template arguments into function template 'g' [with P = <long>]"
//@ diag: 29:27 note "expression evaluates to '1 == 0'"
struct Explicit { explicit operator int *() const; };
template <class...> struct List {};
template <class T> struct Box { using type = int; };
template <class T>
struct Hard {
  static_assert(sizeof(T) == 0);
  using type = int;
};
template <class... P> typename Hard<List<P...>>::type f(List<P...>, typename Box<P>::type *...);
int f(...);
int a = f(List<char>(), 1);
int b = f(List<short>(), Explicit());
template <class... P>
typename Hard<List<P...>>::type g(List<P...>, int = 0, typename Box<P>::type *...);
int g(...);
int c = g(List<long>());
