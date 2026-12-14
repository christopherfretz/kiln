// [namespace.udecl]/10 (WP-5267): a shadow of the destination namespace's
// own function adds no overload. The same using-declaration can bring in
// a different overload from the nominated namespace.
//@ expect: compile-ok
//@ strict-diags
//@ written-refs: using-shadow-round-trip.refs
namespace llvm {
namespace support {
namespace endian {
template <class T> T byte_swap(T v, int e);
}
}
}

namespace mason {
namespace support {
namespace endian {
using ::llvm::support::endian::byte_swap;
template <class T> T byte_swap(T v);
}
}
}

namespace llvm {
namespace support {
namespace endian {
using ::mason::support::endian::byte_swap;
inline int f() { return byte_swap<int>(1, 0) + byte_swap<int>(1); }
}
}
}
