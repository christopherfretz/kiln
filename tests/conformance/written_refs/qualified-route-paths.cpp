// A qualified route can visit inline namespaces between explicit using
// directives. The ordinary spelling preserves those same path steps.
// A cycle may be traversed past, but cannot repeat a path step.
//@ written-refs: qualified-route-paths.refs
namespace data {
constexpr int value() { return 11; }
namespace leaf { constexpr int entry = 12; }
}
namespace hop {
inline namespace v1 {
using namespace ::data;
constexpr int version() { return 13; }
}
}
namespace surface { using namespace ::hop; }

static_assert(surface::value() == 11);
static_assert(surface::leaf::entry == 12);
static_assert(surface::version() == 13);
namespace surface {
static_assert(value() + version() == 24);
}

namespace cycle_b {}
namespace cycle_a { using namespace ::cycle_b; }
namespace cycle_b {
using namespace ::cycle_a;
using namespace ::data;
}
static_assert(cycle_a::value() == 11);
