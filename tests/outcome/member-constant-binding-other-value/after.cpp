namespace other { struct Tag {}; template <class T> constexpr int shift_of(Tag, T) { return 3; } }
namespace lib { template <class B, class S> struct Impl {
  static constexpr S Mask = S(1) << shift_of(other::Tag(), B());
  static S clear(S v) { return v & ~Mask; } }; }
namespace acme { struct F {}; constexpr int shift_of(other::Tag, F) { return 4; } }
unsigned use(unsigned v) { return lib::Impl<acme::F, unsigned>::clear(v); }
