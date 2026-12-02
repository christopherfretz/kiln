// [class.union.general]/6, [expr.new], [expr.const]/5.10: a placement new
// (std::construct_at) may begin the lifetime of an inactive union member
// itself, which makes it the active member, but not of a strict
// subobject of one: an element of an inactive array member, or a member
// of an inactive class member, is "construction of subobject of member"
// (WP-3905). Before C++26; at C++26 an element of an inactive array
// member activates the array (P3726R2 as GCC implements it, spec/oven.md
// "C++26 union lifetime").
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 28:15 error "static assertion expression is not an integral constant expression"
//@ diag: 23:75 note "construction of subobject of member 'b' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 27:42 note "in call to 'construct_at<int, int>(&u.b[0], 5)'"
//@ diag: 28:15 note "in call to 'elem()'"
//@ diag: 33:15 error "static assertion expression is not an integral constant expression"
//@ diag: 23:75 note "construction of subobject of member 'p' of union with active member 'a' is not allowed in a constant expression"
//@ diag: 32:47 note "in call to 'construct_at<int, int>(&w.p.y, 5)'"
//@ diag: 33:15 note "in call to 'member_of()'"
using size_t = decltype(sizeof(0));
void *operator new(size_t, void *p) noexcept { return p; }
namespace std {
template <class T, class U> constexpr T *construct_at(T *p, U u) { return ::new ((void *)p) T(u); }
} // namespace std

union U { int a[2]; int b[2]; };
constexpr int elem() { U u{.a = {1, 2}}; std::construct_at(&u.b[0], 5); return u.b[0]; }
static_assert(elem() == 5);

struct P { int x; int y; };
union W { int a[2]; P p; };
constexpr int member_of() { W w{.a = {1, 2}}; std::construct_at(&w.p.y, 5); return w.p.y; }
static_assert(member_of() == 5);

// The member itself: it becomes the active member.
union V { int a[2]; int b; };
constexpr int member() { V v{.a = {1, 2}}; std::construct_at(&v.b, 5); return v.b; }
static_assert(member() == 5);

// An element of the active member.
constexpr int active_elem() { U u{.a = {1, 2}}; std::construct_at(&u.a[1], 7); return u.a[0] + u.a[1]; }
static_assert(active_elem() == 8);
