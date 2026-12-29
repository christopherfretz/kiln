namespace lib { namespace detail { template <class E> constexpr E operator~(E v) { return v; } } using ::lib::detail::operator~; }
namespace old { using ::lib::detail::operator~; enum class F { a }; F g(F f) { return ~f; } }
int main() { return (int)old::g(old::F::a); }
