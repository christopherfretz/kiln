//@ expect: run
//@ std: c++20
//@ args: -w
//@ xfail(kiln): WP-6441, checking a dependent reference with a non-dependent element stops the compiler
int k;
template <class T> int f() {
    int *q = nullptr;
    const T *const volatile &r = {q};
    q = &k;
    return r == nullptr;
}
int main() { return f<int>(); }
