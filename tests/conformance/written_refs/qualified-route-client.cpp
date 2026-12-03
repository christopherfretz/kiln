// A leading global qualifier starts lookup at the translation unit.
// Namespace components retain their own directive and path. A directive
// into an unnamed namespace can be implicit.
//@ written-refs: qualified-route-client.refs
//@ args: -fkiln-written-ref-keys
namespace x {
constexpr int f(int) { return 1; }
namespace a { constexpr int f() { return 2; } }
}
namespace through { using namespace ::x; }
using namespace through;
static_assert(::f(0) == 1);
static_assert(::a::f() == 2);
static_assert(f(0) == 1);
namespace legacy { using namespace ::x; }
static_assert(legacy::a::f() == 2);

namespace {
constexpr int hidden() { return 3; }
namespace hidden_inner { constexpr int nested() { return 4; } }
}
static_assert(::hidden() == 3);
static_assert(::hidden_inner::nested() == 4);
static_assert(hidden() == 3);

namespace l { constexpr int select(int) { return 5; } }
namespace r { constexpr int select(long) { return 6; } }
namespace legacy {
using namespace l;
using namespace r;
}
template<class T> constexpr int use(T t) { return legacy::select(t); }
static_assert(use(0) == 5 && use(0L) == 6);

template<class T, class = void> struct C {};
template<class T> struct C<T, decltype(void(legacy::select(T{})))> {
  int used;
};
C<int> i{0};
C<long> j{0};

namespace redeclared {
struct Tag;
struct Tag {};
}
redeclared::Tag same_tag;
