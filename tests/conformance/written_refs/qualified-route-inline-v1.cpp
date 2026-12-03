// The same qualified and ordinary spellings as qualified-route-inline-v2.cpp,
// with the first inline namespace active in this translation unit.
//@ written-refs: qualified-route-inline-v1.refs
namespace versioned {
inline namespace v1 { constexpr int read(int) { return 1; } }
namespace v2 { constexpr int read(int) { return 2; } }
}
static_assert(versioned::read(0) == 1);
namespace versioned {
static_assert(read(0) == 1);
}
