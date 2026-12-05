// WP-4632: a vector bound supplies its own type when nothing else deduces T.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 12121212121212

using Sz = decltype(sizeof(0));
using Gnu4 = char __attribute__((vector_size(4)));
using Ext4 = char __attribute__((ext_vector_type(4)));
using Space4 = int __attribute__((address_space(4)));
template<class T, T N> using Gnu = char __attribute__((vector_size(N)));
template<class T, T N> using Ext = char __attribute__((ext_vector_type(N)));
template<unsigned N> using Space = int __attribute__((address_space(N)));

template<class T, T N> int only_gnu(Gnu<T, N>) { static int n; return ++n; }
template<class T, T N> int only_ext(Ext<T, N>) { static int n; return ++n; }
template<auto N> int auto_gnu(Gnu<decltype(N), N>) { static int n; return ++n; }
template<auto N> int auto_ext(Ext<decltype(N), N>) { static int n; return ++n; }
template<class T, T N> int only_array(int (&)[N]) { static int n; return ++n; }
template<int N> int fixed_width(_BitInt(N)) { static int n; return ++n; }
template<unsigned N> int fixed_space(Space<N>*) { static int n; return ++n; }

template<class> struct GnuPattern;
template<class T, T N> struct GnuPattern<Gnu<T,N>> { using type = T; };
template<class> struct ExtPattern;
template<class T, T N> struct ExtPattern<Ext<T,N>> { using type = T; };
static_assert(__is_same(GnuPattern<Gnu4>::type, unsigned int));
static_assert(__is_same(ExtPattern<Ext4>::type, int));

int main() {
  int a[4];
  auto *p = static_cast<Space4*>(nullptr);
  __builtin_printf("%d", only_gnu(Gnu4{}));
  __builtin_printf("%d", only_gnu<unsigned int, 4>(Gnu4{}));
  __builtin_printf("%d", only_ext(Ext4{}));
  __builtin_printf("%d", only_ext<int, 4>(Ext4{}));
  __builtin_printf("%d", auto_gnu(Gnu4{}));
  __builtin_printf("%d", auto_gnu<4u>(Gnu4{}));
  __builtin_printf("%d", auto_ext(Ext4{}));
  __builtin_printf("%d", auto_ext<4>(Ext4{}));
  __builtin_printf("%d", only_array(a));
  __builtin_printf("%d", only_array<Sz, 4>(a));
  __builtin_printf("%d", fixed_width(static_cast<_BitInt(4)>(0)));
  __builtin_printf("%d", fixed_width<4>(static_cast<_BitInt(4)>(0)));
  __builtin_printf("%d", fixed_space(p));
  __builtin_printf("%d\n", fixed_space<4>(p));
}
