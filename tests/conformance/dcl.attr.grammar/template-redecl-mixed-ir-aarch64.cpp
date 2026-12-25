// Further forms of attributes on an earlier declaration of a template
// (spec/sema-templates.md "Attributes of a specialization", WP-5800):
// `ms_struct` / `gcc_struct`, explicit specializations of members, a
// declaration after the first specialization, a definition after a use.
//@ expect: ir
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu -Wno-ignored-attributes
template <class T> struct __attribute__((ms_struct)) A;
template <class T> struct A { char a : 4; T b : 4; };
template <class T> struct __attribute__((gcc_struct)) G;
template <class T> struct G { char a : 4; T b : 4; };
template <class T> struct O { struct __attribute__((ms_struct)) M; };
template <class T> struct O<T>::M { char a : 4; T b : 4; };
template <class T> struct A<T *>;
template <class T> struct __attribute__((ms_struct)) A<T *>;
template <class T> struct A<T *> { char a : 4; int b : 4; };
template <> struct __attribute__((ms_struct)) A<long>;
template <> struct A<long> { char a : 4; int b : 4; };
template <> struct __attribute__((ms_struct)) O<long>::M;
template <> struct O<long>::M { char a : 4; int b : 4; };
template <class U> struct OO { template <class T> struct M { char c; T i; }; };
template <> template <> struct __attribute__((packed)) OO<int>::M<int>;
template <> template <> struct OO<int>::M<int> { char c; int i; };
int sizes[] = {sizeof(A<int>), sizeof(G<int>), sizeof(O<int>::M), sizeof(A<int *>),
               sizeof(A<long>), sizeof(O<long>::M), sizeof(OO<int>::M<int>),
               sizeof(OO<int>::M<long>)};

template <class T> struct __attribute__((packed)) L { char c; T i; };
L<int> early;
template <class T> struct __attribute__((aligned(64))) L;
L<long> late;
template <class T> struct __attribute__((packed)) I;
I<int> *ptr;
template <class T> struct I { char c; T i; };
int more[] = {sizeof(L<int>), sizeof(L<long>), sizeof(I<int>)};

template <class T> extern int nonmember;
int *np = &nonmember<int>;
template <class T> __attribute__((aligned(64))) int nonmember = 3;
struct D { template <class T> static int m; };
int *dp = &D::m<int>;
template <class T> __attribute__((aligned(64), section("s_late"))) int D::m = 3;
int use(int i) { return sizes[i] + more[i] + *np + *dp; }

// `annotate`s with different strings are all kept, one with the same string
// is replaced. (One line number for all: an annotation has its line.)
struct N {
#line 100
  template <class T> __attribute__((annotate("a"))) static T both;
#line 100
  template <class T> __attribute__((annotate("same", 1))) static T one;
};
#line 100
template <class T> __attribute__((annotate("b"))) T N::both = 1;
#line 100
template <class T> __attribute__((annotate("same", 2))) T N::one = 1;
int annotated() { return N::both<int> + N::one<int>; }
