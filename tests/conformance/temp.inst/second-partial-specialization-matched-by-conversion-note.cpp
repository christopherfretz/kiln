// Overload resolution completes Q<int *> to convert the argument `3`. The
// match of its first partial specialization completes another class, Z<int>,
// to convert another operand; the note of the second match names `3` again.
//
// clang adds a note for Q<int *> itself, which kiln leaves out; hence `0-1`.
//@ expect: compile-ok
//@ verify
// expected-error@+1 {{type 'int *' cannot be used prior to '::' because it has no members}}
template <class T> struct P { using type = typename T::none; };
template <class T> struct Z {};
int g(...);
int g(const Z<int> &);
template <class T, class U = void> struct Q {};
template <class T> struct Q<T *, decltype(void(sizeof(g(T()))))> {};
// expected-note@+1 {{in instantiation of template class 'P<int *>' requested here}}
template <class T> struct Q<T, typename P<T>::type> {};
int t(...);
int t(const Q<int *> &);
// expected-note@+2 {{during template argument deduction for class template partial specialization 'Q<T, typename P<T>::type>' [with T = int *]}}
// expected-note@+1 0-1 {{in instantiation of template class 'Q<int *>' requested here}}
int x = t(3);
