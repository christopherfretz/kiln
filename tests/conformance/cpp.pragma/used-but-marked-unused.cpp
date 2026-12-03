// [cpp.pragma]/1: -Wused-but-marked-unused warns on uses of declarations
// marked with '#pragma unused(...)', '__attribute__((unused))', or
// '[[gnu::unused]]', and does not warn on C++17 '[[maybe_unused]]'. WP-4162.
//@ expect: compile-ok
//@ args: -Wused-but-marked-unused
//@ strict-diags
//@ diag: 31:9 warning "'x' was marked unused but was used"
//@ diag: 36:13 warning "'x' was marked unused but was used"
//@ diag: 37:13 warning "'x' was marked unused but was used"
//@ diag: 37:17 warning "'x' was marked unused but was used"
//@ diag: 44:9 warning "'x' was marked unused but was used"
//@ diag: 45:13 warning "'x' was marked unused but was used"
//@ diag: 52:9 warning "'x' was marked unused but was used"
//@ diag: 58:9 warning "'x' was marked unused but was used"
//@ diag: 63:28 warning "'g_after' was marked unused but was used"
//@ diag: 67:9 warning "'g_before' was marked unused but was used"
//@ diag: 81:13 warning "'z' was marked unused but was used"
//@ diag: 92:13 warning "'x' was marked unused but was used"
//@ diag: 93:13 warning "'y' was marked unused but was used"
//@ diag: 94:13 warning "'p' was marked unused but was used"
//@ diag: 95:5 warning "'unused_fn' was marked unused but was used"
//@ diag: 102:45 warning "'f' was marked unused but was used"
//@ diag: 105:1 warning "'UnusedT' was marked unused but was used"
//@ diag: 108:30 warning "'UnusedCtor' was marked unused but was used"
//@ diag: 113:11 warning "'x' was marked unused but was used"
//@ diag: 113:11 warning "'x' was marked unused but was used"
//@ diag: 118:5 note "in instantiation of function template specialization"
void used_before(int x) {
    int y = x;
    (void)y;
#pragma unused(x)
}

void used_after(int x) {
#pragma unused(x)
    int y = x;
    int z = x + x;
    (void)y;
    (void)z;
}

void used_before_and_after(int x) {
    int a = x;
#pragma unused(x)
    int b = x;
    (void)a;
    (void)b;
}

void void_cast_before(int x) {
    (void)x;
#pragma unused(x)
}

void assign_before() {
    int x = 1;
    x = 2;
#pragma unused(x)
}

int g_after = 1;
#pragma unused(g_after)
int use_g_after() { return g_after; }

int g_before = 1;
int use_g_before() { return g_before; }
#pragma unused(g_before)

void non_odr_before(int p) {
    int s = sizeof(p);
    (void)s;
#pragma unused(p)

    constexpr int cx = 1;
    int cy = cx;
    (void)cy;
#pragma unused(cx)

    constexpr int z = 1;
#pragma unused(z)
    int w = z;
    (void)w;
}

__attribute__((unused)) static void unused_fn() {}
[[maybe_unused]] static void maybe_unused_fn() {}

void attrs(int p __attribute__((unused)), [[maybe_unused]] int mp) {
    int x __attribute__((unused)) = 1;
    [[gnu::unused]] int y = 2;
    [[maybe_unused]] int mx = 3;
    int a = x;
    int b = y;
    int c = p;
    unused_fn();
    maybe_unused_fn();
    int d = mx + mp;
    (void)a; (void)b; (void)c; (void)d;
}

struct HasUnusedField { int f __attribute__((unused)); };
int read_field(HasUnusedField s) { return s.f; }

typedef int UnusedT __attribute__((unused));
UnusedT tv = 1;

struct UnusedCtor { __attribute__((unused)) UnusedCtor() {} };
void use_ctor() { UnusedCtor c; (void)c; }

template<typename T>
void tmpl_used_after(T x) {
#pragma unused(x)
    T y = x;
    (void)y;
}

void inst() {
    tmpl_used_after(1);
}
