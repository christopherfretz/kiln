// Both namespaces are associated: the unqualified call sees the redeclaration of line 7, `q::f` the using-declaration of line 5,
// which names the declaration of line 4. `requal_admissible` for the use on line 8, target `q`: Ok("q::").
namespace q { struct U {}; }
namespace p { struct T {}; constexpr int f(T, q::U, int) { return 1; } }
namespace q { using p::f;
template<class... A> constexpr int f(p::T, U, A...) { return 2; } }
namespace p { constexpr int f(T, q::U, int = 5); }
constexpr int as_written = f(p::T{}, q::U{});
constexpr int as_certified = q::f(p::T{}, q::U{});
int main() { return __builtin_printf("f=%d q::f=%d\n", as_written, as_certified) < 0; }
