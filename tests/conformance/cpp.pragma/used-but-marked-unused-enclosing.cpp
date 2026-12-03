// [cpp.pragma]/1: -Wused-but-marked-unused is suppressed inside a function
// that is itself marked '[[maybe_unused]]' or GNU 'unused', while uses inside
// nested lambdas, local-class methods, and default arguments still warn
// (matching clang 19/22). WP-4162.
//@ expect: compile-ok
//@ args: -Wused-but-marked-unused
//@ strict-diags
//@ diag: 32:28 warning "'gu' was marked unused but was used"
//@ diag: 37:28 warning "'gu' was marked unused but was used"
//@ diag: 42:40 warning "'gu' was marked unused but was used"
//@ diag: 51:59 warning "'gu' was marked unused but was used"
//@ diag: 68:27 warning "'gu' was marked unused but was used"
__attribute__((unused)) int gu = 1;
__attribute__((unused)) int gfn() { return 1; }

[[maybe_unused]] static int in_maybe_unused() { return gu + gfn(); }
__attribute__((unused)) static int in_gnu_unused() { return gu + gfn(); }
[[gnu::unused]] static int in_cxx_gnu_unused() { return gu; }

[[maybe_unused]] static int redecl_before();
static int redecl_before() { return gu; }

static int redecl_after();
[[maybe_unused]] static int redecl_after() { return gu; }

[[maybe_unused]] static int pragma_before_in_unused(int x) {
#pragma unused(x)
    return x;
}

[[maybe_unused]] static int nested_lambda_in_maybe_unused() {
    auto l = []() { return gu; };
    return l();
}

__attribute__((unused)) static int nested_lambda_in_gnu_unused() {
    auto l = []() { return gu; };
    return l();
}

[[maybe_unused]] static int nested_local_struct() {
    struct S { static int m() { return gu; } };
    return S::m();
}

[[maybe_unused]] static int lambda_init_capture() {
    auto l = [y = gu]() { return y; };
    return l();
}

[[maybe_unused]] static int defarg_not_suppressed(int a = gu) { return a; }

struct CtorMemInit {
    int x;
    [[maybe_unused]] CtorMemInit() : x(gu) {}
};

template <typename T>
[[maybe_unused]] static int tmpl_unused() {
    return gu;
}

template <>
int tmpl_unused<int>() { return gu; }

int inst_tmpl() { return tmpl_unused<double>() + tmpl_unused<int>(); }

int normal_use() { return gu; }
