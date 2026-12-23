// [expr.ass]/1, [expr.pre.incr]/1, [temp.type]/2.4, Itanium C++ ABI
// 5.1.5.4: the lvalue an assignment, compound assignment or prefix
// increment of a union array element, or of a member of one (directly,
// through `.*` or through a base class), yields designates the union
// member it was formed through, so a pointer template argument formed from
// it carries that member's union selector (`_0`), as `&u.b[1]` does, after
// a sibling member became active (WP-3904).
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

struct E { int e; };
struct Bx { int k; };
struct Dx : Bx { int z; };
union V { E a[2]; E b[2]; };
union W { Dx a[2]; Dx b[2]; };
template <const int *> int fi() { return 0; }
template <const int *> int fj() { return 0; }
template <const int *> int fk() { return 0; }
template <const int *> int fl() { return 0; }
struct M1 { V v; const int *p; constexpr M1() : v{.b = {{1}, {2}}}, p(&++v.b[1].e) { v.a[0] = E{3}; v.a[1] = E{3}; } };
inline constexpr M1 m1;
template int fi<m1.p>();
struct M2 { V v; const int *p; constexpr M2() : v{.b = {{1}, {2}}}, p(&(v.b[1].e += 4)) { v.a[0] = E{3}; v.a[1] = E{3}; } };
inline constexpr M2 m2;
template int fj<m2.p>();
constexpr int E::*pm = &E::e;
struct M3 { V v; const int *p; constexpr M3() : v{.b = {{1}, {2}}}, p(&(v.b[1].*pm += 4)) { v.a[0] = E{3}; v.a[1] = E{3}; } };
inline constexpr M3 m3;
template int fk<m3.p>();
struct M4 { W w; const int *p; constexpr M4() : w{.b = {}}, p(&++w.b[1].k) { w.a[0] = Dx{}; w.a[1] = Dx{}; } };
inline constexpr M4 m4;
template int fl<m4.p>();
