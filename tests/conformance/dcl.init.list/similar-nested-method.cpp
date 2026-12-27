//@ expect: run
//@ std: c++20
//@ args: -w
//@ skip(gcc): g++ rejects the nested braces around a scalar
//@ xfail(kiln): WP-6441, the template loses a brace pair and binds the reference to q
int k;
struct S { int h(const int *const &r, int *&q) { q = &k; return r == nullptr; } };
template <class T> int f() {
    int *q = nullptr;
    S s;
    auto p = &S::h;
    return (s.*p)({{q}}, q);
}
int main() { return f<int>() ? 0 : 1; }
