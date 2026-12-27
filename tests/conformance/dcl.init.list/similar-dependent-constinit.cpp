//@ expect: run
//@ std: c++20
//@ args: -w
//@ xfail(kiln): WP-6441, checking a dependent reference with a non-dependent element stops the compiler
int k;
int *g;
template <class T> int f() {
    constinit static const T *const &r = {g};
    g = &k;
    return r == nullptr;
}
int main() { return f<int>(); }
