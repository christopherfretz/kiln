// KNOWN DEVIATION (WP-6641), pinned as it is today, as in
// dcl.array/array-of-enumeration-aligned-later-in-template-errors.cpp, here with a class
// whose layout depends on the array, its element or the enumeration. The error keeps the
// program from a wrong layout: a class here takes the alignment of the definition for a
// member of type `E` or `E[N]` (WP-6246).
//@ std: c++20
//@ skip(clang): accepts them, sizeof(E[N]) is N
//@ skip(gcc): accepts them, sizeof(E[N]) is N
//@ expect: compile-fail
//@ diag: 25 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 26 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 27 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 28 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 29 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 30 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 31 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 32 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 33 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 34 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 35 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 36 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
enum E : char;
template <class T> struct Parameter { T a; };
template <class T> int parameter(T &) { return sizeof(Parameter<T>); }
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
int v0 = sizeof(Member<3>);
int v1 = plain_member<3>();
int v2 = copied<3>();
int v3 = reference<3>();
int v4 = argument<3>();
int v5 = deduced<3>();
int v6 = type_of<3>();
int v7 = element<3>();
int v8 = initialized<3>();
int v9 = range<3>();
int v10 = binding<3>();
int v11 = binding_member<3>();
