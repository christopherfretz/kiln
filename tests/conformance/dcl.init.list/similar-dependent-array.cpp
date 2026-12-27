//@ expect: run
//@ std: c++20
//@ args: -w
//@ xfail(kiln): WP-6441, checking a dependent reference with a non-dependent element stops the compiler
template <class T> int f() {
    int q[2] = {0, 5};
    const T (&r)[2] = {q};
    return r[1] != 5;
}
int main() { return f<int>(); }
