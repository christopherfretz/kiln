// [dcl.array]/1: an array whose element type is a template parameter is checked
// when the template is instantiated, with a dependent and with a variable bound,
// also in a new-expression: an enumeration whose `aligned` attribute raises its
// alignment above its size is no element type (WP-6345).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 14 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 16 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 18 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 20 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 22 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
enum E : char;
enum __attribute__((aligned(8))) E : char { X };
template <class T> struct Outer { template <int N> int size() { return sizeof(T[N]); } };
int a = Outer<E>().size<3>();
template <class T> void new_variable(int n) { delete[] new T[n]; }
void b() { new_variable<E>(3); }
template <class T, int N> void new_value() { delete[] new T[N]; }
void c() { new_value<E, 3>(); }
template <class T> int variable_bound(int n) { return sizeof(T[n]); }
int d = variable_bound<E>(3);
template <class T, int N> using Alias = T[N];
int e = sizeof(Alias<E, 3>);
