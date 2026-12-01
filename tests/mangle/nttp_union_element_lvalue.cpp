// [expr.ass]/1, [expr.pre.incr]/1, [temp.type]/2.4, Itanium C++ ABI
// 5.1.5.4: the lvalue an assignment, compound assignment or prefix
// increment of a union array element yields designates the member it was
// formed through, so a pointer template argument formed from it carries
// that member's union selector (`_0`), as `&u.b[1]` does, after a sibling
// member became active (WP-3904).
template <const int *> int ei() { return 0; }
template <const int *> int ej() { return 0; }
template <const int *> int ek() { return 0; }
template <const int *> int el() { return 0; }
template <const int *> int em() { return 0; }
union U { int a[2]; int b[2]; };
struct T { U u; const int *p; constexpr T() : u{.b = {1, 2}}, p(&++u.b[1]) { u.a[0] = 3; u.a[1] = 3; } };
inline constexpr T t;
template int ei<t.p>();
struct T2 { U u; const int *p; constexpr T2() : u{.b = {1, 2}}, p(&(u.b[1] = 4)) { u.a[0] = 3; u.a[1] = 3; } };
inline constexpr T2 t2;
template int ej<t2.p>();
struct T3 { U u; const int *p; constexpr T3() : u{.b = {1, 2}}, p(&(u.b[1] += 4)) { u.a[0] = 3; u.a[1] = 3; } };
inline constexpr T3 t3;
template int ek<t3.p>();
struct T4 { U u; const int *p; constexpr T4() : u{.b = {1, 2}}, p(&u.b[1]) { u.a[0] = 3; u.a[1] = 3; } };
inline constexpr T4 t4;
template int el<t4.p>();
struct T5 { U u; const int *p; constexpr T5() : u{.b = {1, 2}}, p(&static_cast<int&>(u.b[1])) { u.a[0] = 3; u.a[1] = 3; } };
inline constexpr T5 t5;
template int em<t5.p>();
