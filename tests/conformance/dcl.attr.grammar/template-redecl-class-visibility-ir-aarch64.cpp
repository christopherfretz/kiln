// Attributes of a class template's declarations that are read from the
// template, not copied onto a specialization: `visibility` and
// `type_visibility`, which an explicit instantiation's own replace, and
// `abi_tag`, which the mangled name takes from the template once.
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: ir
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu
#define VIS(x) __attribute__((visibility(#x)))
#define TYPE_VIS(x) __attribute__((type_visibility(#x)))
template <class T> struct VIS(hidden) A;
template <class T> struct A { void f(); static int s; virtual ~A(); };
template <class T> void A<T>::f() {}
template <class T> int A<T>::s = 1;
template <class T> A<T>::~A() {}
template struct VIS(default) A<int>;
template struct A<long>;
extern template struct VIS(protected) A<short>;
void use(A<short> &a) { a.f(); a.s = 3; }

template <class T> struct TYPE_VIS(hidden) B;
template <class T> struct B { virtual ~B(); };
template <class T> B<T>::~B() {}
template struct TYPE_VIS(default) B<int>;
template struct B<long>;

template <class T> struct __attribute__((abi_tag("tag"))) C;
template <class T> struct C { void f(); };
template <class T> void C<T>::f() {}
template struct C<int>;
void take(C<int>) {}
