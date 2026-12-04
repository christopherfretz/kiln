// The same qualified and ordinary spellings as qualified-route-inline-v1.cpp,
// with the second inline namespace active in this translation unit.
//@ written-refs: qualified-route-inline-v2.refs
namespace versioned {
namespace v1 { constexpr int read(int) { return 1; } }
inline namespace v2 { constexpr int read(int) { return 2; } }
}
static_assert(versioned::read(0) == 2);
namespace versioned {
static_assert(read(0) == 2);
}
