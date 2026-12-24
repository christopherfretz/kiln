namespace p { struct T {};
template<class U, class V> int f(T, U) { return 1; }
int f(T, ...) { return 2; } }
namespace q { using p::f; }
int before = q::f(p::T{}, 0);
namespace p { template<class U, class V = int> int f(T, U); }
int after = q::f(p::T{}, 0);
int plain = f(p::T{}, 0);
template<class U, class V> int g(U) { return 1; } int g(...) { return 2; }
namespace r { using ::g; }
template<class U, class V = int> int g(U);
int cr = r::g(0), c = g(0);
int main() { return __builtin_printf("before=%d after=%d plain=%d r::g=%d g=%d\n", before, after, plain, cr, c) < 0; }
