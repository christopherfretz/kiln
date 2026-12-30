namespace lib { namespace detail { template <class E> constexpr E operator~(E v) { return v; } } using ::lib::detail::operator~; }
namespace lib { using ::lib::detail::operator~; enum class F { a }; F g(F f) { return ~f; } }
int main() { return (int)lib::g(lib::F::a); }
