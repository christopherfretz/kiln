// [dcl.array]/1, [basic.align]/1: an element type is checked where the array is
// written, if it is complete there. An `aligned` typedef of a class that a
// template names before the class is defined, or before the specialization
// `S<int>` is instantiated, is checked when the template is instantiated: the
// size, 4, is not a multiple of the alignment, 16 (WP-6345).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 21 error "size of array element of type 'AS' (aka 'S<int>') (4 bytes) isn't a multiple of its alignment (16 bytes)"
//@ diag: 22 error "size of array element of type 'AS' (aka 'S<int>') (4 bytes) isn't a multiple of its alignment (16 bytes)"
//@ diag: 23 error "size of array element of type 'AS' (aka 'S<int>') (4 bytes) isn't a multiple of its alignment (16 bytes)"
//@ diag: 24 error "size of array element of type 'AS' (aka 'S<int>') (4 bytes) isn't a multiple of its alignment (16 bytes)"
//@ diag: 25 error "size of array element of type 'AD' (aka 'D') (4 bytes) isn't a multiple of its alignment (16 bytes)"
//@ diag: 26 error "size of array element of type 'AD' (aka 'D') (4 bytes) isn't a multiple of its alignment (16 bytes)"
//@ diag: 28 error "size of array element of type 'AD' (aka 'D') (4 bytes) isn't a multiple of its alignment (16 bytes)"
//@ diag: 39 error "size of array element of type 'AU' (aka 'S<unsigned int>') (4 bytes) isn't a multiple of its alignment (16 bytes)"
//@ diag: 42 error "size of array element of type 'AF' (aka 'S<float>') (4 bytes) isn't a multiple of its alignment (16 bytes)"
template <class T> struct S { T x; };
typedef S<int> AS __attribute__((aligned(16)));
struct D;
typedef D AD __attribute__((aligned(16)));
template <int N> int size() { return sizeof(AS[N]); }
template <int N> int variable() { static AS a[N]; return sizeof(a); }
template <int N> struct Member { AS a[N]; };
template <class T> int variable_bound(int n) { return sizeof(AS[n]); }
template <int N> int declared() { return sizeof(AD[N]); }
template <int N> using Alias = AD[N];
template <int N> int through_alias() { return sizeof(Alias<N>); }
template <class T> struct Known_bound { static AD (*p)[sizeof(sizeof(T))]; };
struct D { int x; };
S<int> s;
int a = size<3>();
int b = variable<3>();
Member<3> c;
int d = variable_bound<int>(3);
int e = declared<3>();
int f = through_alias<3>();
Known_bound<int> g;
typedef S<unsigned> AU __attribute__((aligned(16)));
template <int N> void new_value() { delete[] new AU[N]; }
void h() { new_value<3>(); }
typedef S<float> AF __attribute__((aligned(16)));
template <class T> void new_variable(int n) { delete[] new AF[n]; }
void i() { new_variable<int>(3); }
