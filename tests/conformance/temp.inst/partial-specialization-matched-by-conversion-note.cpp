// An error while the partial
// specializations of a class are matched, which overload resolution
// completes to convert an argument, has a note that names the argument.
//@ expect: compile-fail
//@ diag: 8:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 10:41 note "in instantiation of template class 'P<int>' requested here"
//@ diag: 13:19 note "during template argument deduction for class template partial specialization 'Q<T, typename P<T>::type>' [with T = int]"
template <class T> struct P { using type = typename T::none; };
template <class T, class U = void> struct Q {};
template <class T> struct Q<T, typename P<T>::type> {};
int partial(...);
int partial(const Q<int> &);
int t13 = partial(3);
