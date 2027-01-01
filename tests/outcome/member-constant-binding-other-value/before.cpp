namespace other { struct Tag {}; template <class T> constexpr int shift_of(Tag, T) { return 3; } }
namespace lib { template <class B, class S> struct Impl {
  static constexpr S Mask = S(1) << shift_of(other::Tag(), B());
  static S clear(S v) { return v & ~Mask; } }; }
namespace legacy { struct F {}; }
namespace acme { constexpr int shift_of(other::Tag, legacy::F) { return 4; } }
unsigned use(unsigned v) { return lib::Impl<legacy::F, unsigned>::clear(v); }
