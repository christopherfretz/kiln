namespace n { struct L; extern L x; template<class T> constexpr void* v = &x; }
namespace n {
static_assert(v<int> != nullptr);
struct L { int a; };
}
bool g() { n::L l{}; return n::v<int> != nullptr; }
