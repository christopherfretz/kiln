// [dcl.align]/6, clang `mergeAlignedAttrs` and `checkNewAttributesAfterDef`
// for templates: a class template, a member class and a variable template
// (explicit and partial specializations included) check an `alignas`
// against the earlier declarations'; explicit and partial specializations
// of a class template do not. An attribute after the definition of a class
// template is ignored. spec/sema-templates.md "Attributes of a
// specialization" (WP-5800).
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-deprecated-builtins
//@ diag: 31:27 error "'alignas' must be specified on definition if it is specified on any declaration"
//@ diag: 30:27 note "declared with 'alignas' attribute here"
//@ diag: 33:27 error "redeclaration has different alignment requirement (64 vs 32)"
//@ diag: 32:27 note "previous declaration is here"
//@ diag: 35:42 warning "attribute declaration must precede definition"
//@ diag: 34:27 note "previous definition is here"
//@ diag: 37:34 error "'alignas' must be specified on definition if it is specified on any declaration"
//@ diag: 36:39 note "declared with 'alignas' attribute here"
//@ diag: 53:24 error "'alignas' must be specified on definition if it is specified on any declaration"
//@ diag: 52:20 note "declared with 'alignas' attribute here"
//@ diag: 55:20 error "redeclaration has different alignment requirement (64 vs 32)"
//@ diag: 54:20 note "previous declaration is here"
//@ diag: 56:25 warning "explicit specialization cannot have a storage class"
//@ diag: 57:17 error "'alignas' must be specified on definition if it is specified on any declaration"
//@ diag: 56:13 note "declared with 'alignas' attribute here"
//@ diag: 72:1 warning "'U<int>' is deprecated"
//@ diag: 71:22 note "'U<int>' has been explicitly marked deprecated here"
//@ diag: 82:19 warning "'w2<int>' is deprecated"
//@ diag: 80:22 note "'w2<int>' has been explicitly marked deprecated here"
template <class T> struct alignas(32) A1;
template <class T> struct A1 { T i; };
template <class T> struct alignas(32) A2;
template <class T> struct alignas(64) A2 { T i; };
template <class T> struct A3 { T i; };
template <class T> struct __attribute__((packed)) A3;
template <class T> struct A4 { struct alignas(32) M; };
template <class T> struct A4<T>::M { T i; };

template <class T> struct P;
template <class T> struct alignas(32) P<T *>;
template <class T> struct P<T *> { char c; int i; };
template <class T> struct alignas(32) P<T &>;
template <class T> struct alignas(64) P<T &> { int i; };
template <class T> struct P<T &&> { char c; int i; };
template <class T> struct __attribute__((packed)) P<T &&>;
template <> struct alignas(32) P<int>;
template <> struct P<int> { char c; int i; };
static_assert(alignof(P<int *>) == 4 && alignof(P<int &>) == 64);
static_assert(sizeof(P<int &&>) == 8 && alignof(P<int>) == 4);

template <class T> extern int v;
template <class T> alignas(32) extern int v<T *>;
template <class T> int v<T *> = 1;
template <class T> alignas(32) extern int v<T &>;
template <class T> alignas(64) int v<T &> = 1;
template <> alignas(32) extern int v<int>;
template <> int v<int> = 1;

template <class T> struct __attribute__((trivial_abi)) R;
template <class T> struct R { T i; ~R(); };
template <class T> struct __attribute__((trivial_abi)) R<T *>;
template <class T> struct R<T *> { T *i; ~R(); };
static_assert(__is_trivially_relocatable(R<int>));
static_assert(!__is_trivially_relocatable(R<int *>));

// A use sees the latest declaration of an explicit specialization alone.
template <class T> struct U;
template <> struct [[deprecated]] U<int>;
template <> struct U<int> { int i; };
U<int> *u1;
template <> struct [[deprecated]] U<int>;
U<int> *u2;
template <> struct __attribute__((visibility("hidden"))) U<int>;
template <> struct __attribute__((ms_struct)) U<int>;
template <class T> struct U<T *> { int i; };
template <class T> struct __attribute__((visibility("hidden"))) U<T *>;
// The first declaration of a variable template alone.
template <class T> extern int w1;
template <class T> [[deprecated]] int w1 = 1;
template <class T> [[deprecated]] extern int w2;
template <class T> int w2 = 1;
int w = w1<int> + w2<int>;
