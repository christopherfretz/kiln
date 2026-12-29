namespace o {
template<class T> constexpr T operator~(T a) { return T(~int(a)); }
template<class T> constexpr T operator|(T a, T b) { return T(int(a) | int(b)); }
template<class T> constexpr T operator&(T a, T b) { return T(int(a) & int(b)); }
template<class T> constexpr T operator^(T a, T b) { return T(int(a) ^ int(b)); }
template<class T> T &operator|=(T &a, T b) { return a = a | b; }
template<class T> T &operator&=(T &a, T b) { return a = a & b; }
template<class T> T &operator^=(T &a, T b) { return a = a ^ b; }
}
#define ENABLE \
  using ::o::operator~; using ::o::operator|; using ::o::operator&; using ::o::operator^; \
  using ::o::operator|=; using ::o::operator&=; using ::o::operator^=;
namespace legacy {
ENABLE
enum class A : int;
int f(A a, A b) { a |= b; a &= ~b; a ^= b; return int((a | b) & (a ^ b)); }
}
namespace acme {
ENABLE
enum class B : int;
int g(B a, B b) { a |= b; a &= ~b; a ^= b; return int((a | b) & (a ^ b)); }
}
int main() { return legacy::f(legacy::A(1), legacy::A(2)) + acme::g(acme::B(1), acme::B(2)) - 2; }
