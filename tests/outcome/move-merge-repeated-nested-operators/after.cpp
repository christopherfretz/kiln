namespace lib { namespace detail {
template<class T> constexpr T operator~(T a) { return T(~int(a)); }
template<class T> constexpr T operator|(T a, T b) { return T(int(a) | int(b)); }
template<class T> constexpr T operator&(T a, T b) { return T(int(a) & int(b)); }
template<class T> constexpr T operator^(T a, T b) { return T(int(a) ^ int(b)); }
template<class T> T &operator|=(T &a, T b) { return a = a | b; }
template<class T> T &operator&=(T &a, T b) { return a = a & b; }
template<class T> T &operator^=(T &a, T b) { return a = a ^ b; }
} }
#define ENABLE \
  using ::lib::detail::operator~; using ::lib::detail::operator|; using ::lib::detail::operator&; using ::lib::detail::operator^; \
  using ::lib::detail::operator|=; using ::lib::detail::operator&=; using ::lib::detail::operator^=;
namespace lib {
ENABLE
enum class A : int;
int f(A a, A b) { a |= b; a &= ~b; a ^= b; return int((a | b) & (a ^ b)); }
}
namespace lib {
ENABLE
enum class B : int;
int g(B a, B b) { a |= b; a &= ~b; a ^= b; return int((a | b) & (a ^ b)); }
}
int main() { return lib::f(lib::A(1), lib::A(2)) + lib::g(lib::B(1), lib::B(2)) - 2; }
