// WP-4631. After [temp.deduct.general]/5 substitutes the deduced type,
// a vector size, _BitInt width, or address-space argument has that
// type in the function specialization. Each pair shares a counter.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 1212121212

using Byte = unsigned char;
using Gnu4 = char __attribute__((vector_size(4)));
using Ext4 = char __attribute__((ext_vector_type(4)));
using Space4 = int __attribute__((address_space(4)));
template <class T, T N> using Gnu = char __attribute__((vector_size(N)));
template <class T, T N> using Ext = char __attribute__((ext_vector_type(N)));
template <class T, T N> using Space = int __attribute__((address_space(N)));

template <class T, T N> int gnu(Gnu<T, N>, T) { static int n; return ++n; }
template <class T, T N> int ext(T, Ext<T, N>) { static int n; return ++n; }
template <class T, T N> int width(T, _BitInt(N)) { static int n; return ++n; }
template <class T, T N> int unsigned_width(unsigned _BitInt(N), T) { static int n; return ++n; }
template <class T, T N> int space(Space<T, N>*, T) { static int n; return ++n; }

int main() {
  Gnu4 gv{};
  Ext4 ev{};
  auto *p = static_cast<Space4*>(nullptr);
  __builtin_printf("%d", gnu(gv, Byte{}));
  __builtin_printf("%d", gnu<Byte, 4>(gv, Byte{}));
  __builtin_printf("%d", ext(Byte{}, ev));
  __builtin_printf("%d", ext<Byte, 4>(Byte{}, ev));
  __builtin_printf("%d", width(Byte{}, static_cast<_BitInt(4)>(0)));
  __builtin_printf("%d", width<Byte, 4>(Byte{}, static_cast<_BitInt(4)>(0)));
  __builtin_printf("%d", unsigned_width(static_cast<unsigned _BitInt(1)>(0), true));
  __builtin_printf("%d", unsigned_width<bool, true>(static_cast<unsigned _BitInt(1)>(0), true));
  __builtin_printf("%d", space(p, Byte{}));
  __builtin_printf("%d\n", space<Byte, 4>(p, Byte{}));
}
