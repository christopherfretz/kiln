// [cpp.pragma]/1: '#pragma unused(...)' and '_Pragma("unused(...)")'
// macro-expand their operands during compilation and suppress -Wunused-*
// diagnostics on in-scope variables (including delayed member function bodies
// and templates). WP-4111.
//@ expect: compile-ok
//@ args: -Wall -Wextra
//@ strict-diags
//@ diag: 35:9 warning "unused variable 'kept_unused'"
//@ diag: 44:13 warning "unused variable 'member_kept_unused'"
#define VAR x
#define VARS a, b
#define EXPAND_Z (z)
#define CNT __COUNTER__
#define MK(p, n) p##n
#define XMK(p, n) MK(p, n)

static int g_marked = 1;
#pragma unused(g_marked)

constexpr int c0 = __COUNTER__;
void f(int p) {
    int x = 1;
    int a = 2;
    int b = 3;
    int z = 4;
    int v1 = 5;
    int set_only = 6;
    set_only = 7;
    p = 8;
    #pragma unused(VAR)
    #pragma unused(VARS)
    #pragma unused EXPAND_Z
    #pragma unused(XMK(v, CNT))
    _Pragma("unused(set_only, p)")
    int kept_unused = 9;
}
constexpr int c1 = __COUNTER__;
static_assert(c1 == c0 + 2);

struct S {
    int m(int p) {
        int x = 1;
        #pragma unused(VAR)
        int member_kept_unused = 2;
        return p;
    }
};

template<typename T>
void tf(T p) {
    T x = p;
    #pragma unused(VAR)
}

void use() {
    S s;
    s.m(1);
    tf(1);
}
