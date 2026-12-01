namespace legacy {
struct A { int v = 0; };
struct B { constexpr B() {} constexpr B(A) {} constexpr operator A() const { return A{2}; } };
constexpr bool operator==(A a, B) { return a.v == 2; }
}
namespace acme { constexpr bool operator!=(legacy::A, legacy::B) { return false; } }
static_assert(!(legacy::B{} == legacy::A{}));
