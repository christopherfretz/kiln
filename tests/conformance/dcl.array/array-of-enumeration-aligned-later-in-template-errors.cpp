// KNOWN DEVIATION (WP-6641), pinned as it is today: an array of an opaque enumeration
// in a template is checked again when the template is instantiated. If the definition
// has raised the enumeration's alignment above its size by then, the array is an
// error, although it was valid where it is written; clang and GCC accept all of these.
// The error also keeps the later forms from a wrong class layout: a class here takes
// the alignment of the definition for a member of type `E` or `E[N]` (WP-6246).
//@ std: c++20
//@ skip(clang): accepts them, sizeof(E[N]) is N
//@ skip(gcc): accepts them, sizeof(E[N]) is N
//@ expect: compile-fail
//@ diag: 35 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 36 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 37 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 38 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 39 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 40 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 41 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 42 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 43 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 44 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 45 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 46 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 47 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 48 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 49 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 50 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 51 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 52 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 53 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 54 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
enum E : char;
template <class T> struct Parameter { T a; };
template <class T> int parameter(T &) { return sizeof(Parameter<T>); }
template <class T> int variable(int n) { return alignof(E[n]); }
template <int N> int dependent() { return sizeof(E[N]); }
template <class T> using Alias = E[sizeof(T)];
template <int N> int local() { E a[N]; return sizeof(a); }
template <int N> void allocate() { delete[] new E[N]; }
template <int N> struct Unused { typedef E A[N]; };
template <int N> struct Static { static E a[N]; };
template <int N> int align_of_element() { E a[N]; return alignof(a[0]); }
template <int N> struct Member { E a[N]; };
template <int N> int plain_member() { E a[N]; struct S { char c; E e; }; return sizeof(S); }
template <int N> int copied() { E a[N]; auto f = [a] { return a[0]; }; return sizeof(f); }
template <int N> int reference() { E a[N]; auto &r = a; auto f = [r] { return r[0]; }; return sizeof(f); }
template <int N> int argument() { return sizeof(Parameter<E[N]>); }
template <int N> int deduced() { E a[N]; return parameter(a); }
template <int N> int type_of() { E a[N]; struct S { decltype(a) b; }; return sizeof(S); }
template <int N> int element() { E a[N]; auto x = a[0]; auto f = [x] { return x; }; return sizeof(f); }
template <int N> int initialized() { E a[N]; auto f = [x = a[0]] { return x; }; return sizeof(f); }
template <int N> int range() { E a[N]; int n = 0; for (auto x : a) { auto f = [x] { return x; }; n = sizeof(f); } return n; }
template <int N> int binding() { E a[N]; auto [x, y, z] = a; auto f = [x] { return x; }; return sizeof(f); }
template <int N> int binding_member() { E a[N]; auto [x, y, z] = a; struct S { decltype(x) m; }; return sizeof(S); }
enum __attribute__((aligned(8))) E : char { X };
int v0 = variable<int>(3);
int v1 = dependent<3>();
int v2 = sizeof(Alias<int>);
int v3 = local<3>();
int v4 = (allocate<3>(), 0);
int v5 = sizeof(Unused<3>);
int v6 = sizeof(Static<3>::a);
int v7 = align_of_element<3>();
int v8 = sizeof(Member<3>);
int v9 = plain_member<3>();
int v10 = copied<3>();
int v11 = reference<3>();
int v12 = argument<3>();
int v13 = deduced<3>();
int v14 = type_of<3>();
int v15 = element<3>();
int v16 = initialized<3>();
int v17 = range<3>();
int v18 = binding<3>();
int v19 = binding_member<3>();
