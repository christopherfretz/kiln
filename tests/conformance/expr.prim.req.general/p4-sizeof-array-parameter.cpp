//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ diag: 12:51 warning "sizeof on array function parameter will return size of 'int *' instead of 'int[3]'"
//@ diag: 12:28 note "declared here"
//@ diag: 16:52 warning "sizeof on array function parameter will return size of 'int *' instead of 'int[3]'"
//@ diag: 17:12 note "in instantiation of function template specialization 'size<int>' requested here"
//@ diag: 16:31 note "declared here"
// `sizeof` of an array parameter is the size of a pointer: a warning, but
// not where the type depends on a template parameter (WP-6276). A function
// template's is reported when it is instantiated, not before.
static_assert(requires(int t[3]) { requires sizeof(t) == sizeof(int *); });
template <class T> concept B = requires(T t[3]) { requires sizeof(t) == sizeof(int *); };
template <class... T> concept Pack = requires(T (...t)[3]) { requires (... && (sizeof(t) == sizeof(int *))); };
static_assert(B<int> && Pack<int, char>);
template <class T> int size(T t[3]) { return sizeof(t); }
int four = size<int>(nullptr);
template <class T> int never(T t[3]) { return sizeof(t); }
