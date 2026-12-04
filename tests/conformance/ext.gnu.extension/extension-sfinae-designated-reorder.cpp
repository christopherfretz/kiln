// The default-on diagnostic for out-of-order designators is a
// substitution failure even inside a GNU __extension__ scope.
//@ std: c++20
//@ args: -pedantic-errors
//@ expect: compile-ok
//@ strict-diags
struct Pair { int a, b; };

template<class T>
constexpr int choose(decltype(T{.b = 1, .a = 2}, 0)) { return 1; }
template<class T> constexpr int choose(...) { return 2; }

constexpr int unary = __extension__ choose<Pair>(0);
__extension__ constexpr int declaration = choose<Pair>(0);

template<class T>
constexpr int local(decltype(__extension__ (T{.b = 1, .a = 2}), 0)) { return 1; }
template<class T> constexpr int local(...) { return 2; }

__extension__ template<class T>
constexpr int template_decl(decltype(T{.b = 1, .a = 2}, 0)) { return 1; }
template<class T> constexpr int template_decl(...) { return 2; }

static_assert(unary == 2);
static_assert(declaration == 2);
static_assert(local<Pair>(0) == 2);
static_assert(template_decl<Pair>(0) == 2);
int result() { return unary + declaration + local<Pair>(0) + template_decl<Pair>(0); }
