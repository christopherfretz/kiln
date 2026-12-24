// The unqualified call finds `p::f` through the using-declaration of line 6, which names the declaration of line 4 (no default argument).
// `p::f` finds the redeclaration of line 7. `requal_admissible` for the use on line 8, target `p`: Ok("p::").
namespace p { struct T {};
constexpr int f(T, int) { return 1; }
template<class... A> constexpr int f(T, A...) { return 2; } }
using p::f;
namespace p { constexpr int f(T, int = 5); }
constexpr int as_written = f(p::T{});
constexpr int as_certified = p::f(p::T{});
int main() { return __builtin_printf("f(p::T{})=%d p::f(p::T{})=%d\n", as_written, as_certified) < 0; }
