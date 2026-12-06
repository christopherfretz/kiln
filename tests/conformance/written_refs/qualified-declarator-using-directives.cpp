// Routes for block directives in namespace-qualified declarators.
//@ std: c++20
//@ written-refs: qualified-declarator-using-directives.refs

namespace legacy {
namespace fs {
constexpr int pick(long) { return 13; }
struct Result {};
constexpr Result choose(long) { return {}; }
}
extern const int x;
constexpr int h2(int);
auto h3() -> fs::Result;
template<class T> extern const int vt;
}

constexpr int pick(int) { return 41; }
struct Global {};
constexpr Global choose(int) { return {}; }

constexpr int legacy::x = [] { using namespace fs; return pick(0); }();
constexpr int legacy::h2(int a = [] { using namespace fs; return pick(0); }()) { return a; }
auto legacy::h3() -> decltype([] { using namespace fs; return choose(0); }()) { return {}; }
template<class T>
constexpr int legacy::vt = [](auto q) { using namespace fs; return pick(q); }(T{});

static_assert(legacy::x == 13);
static_assert(legacy::h2() == 13);
static_assert(legacy::vt<int> == 13);
static_assert(legacy::vt<long> == 13);
