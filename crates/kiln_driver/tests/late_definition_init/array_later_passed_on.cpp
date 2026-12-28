// An element of an array whose bound comes later that a cast to a reference,
// or a library function clang knows, passes on is not read by a fold either.
namespace std {
template <class T> constexpr const T &as_const(T &x) noexcept { return x; }
template <class T> constexpr T *addressof(T &x) noexcept { return __builtin_addressof(x); }
}
int peek();
int early = peek();
extern const int a[];
auto as_const = [x = std::as_const(a[1])] { return x; };
auto address = [x = *__builtin_addressof(a[1])] { return x; };
auto std_address = [x = *std::addressof(a[1])] { return x; };
auto cast = [x = reinterpret_cast<const unsigned &>(a[1])] { return (int)x; };
extern const int a[] = {3, 4, 5};
int peek() { return as_const() + address() + std_address() + cast(); }
int main() { return early + peek(); }
