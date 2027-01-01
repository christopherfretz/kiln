namespace other { struct Tag {}; template <class T> constexpr int shift_of(Tag, T) { return 3; } }
namespace lib { template <class B, class S> struct Impl {
  static constexpr S Mask = S(1) << shift_of(other::Tag(), B());
  static S clear(S v) { return v & ~Mask; } }; }
namespace acme { template <class T> constexpr int shift_of(T *, T) { return 9; } }
namespace legacy { struct F {}; }
unsigned use(unsigned v) { return lib::Impl<legacy::F, unsigned>::clear(v); }
