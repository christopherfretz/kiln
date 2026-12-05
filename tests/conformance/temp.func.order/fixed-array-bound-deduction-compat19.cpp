// WP-4584: Clang 19 accepts the fixed-bound deduction without checking the
// bound's conversion to the other template's argument type.
//@ std: c++20
//@ requires: clang<22
//@ expect: compile-ok
//@ strict-diags
template<class T, T N> char po(int (&)[N], T);
template<class T> long po(int (&)[1], T);
int a1[1];
static_assert(__is_same(decltype(po(a1, (unsigned char)0)), long));

template<class T, T N> char reverse(T, int (&)[N]);
template<class T> long reverse(T, int (&)[3]);
int a3[3];
static_assert(__is_same(decltype(reverse((unsigned char)0, a3)), long));

template<class T, T... Ns> char pack(T, int (&...args)[Ns]);
template<class U> long pack(U, int (&)[1], int (&)[3]);
static_assert(__is_same(decltype(pack((unsigned char)0, a1, a3)), long));
