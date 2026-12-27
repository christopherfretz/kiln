//@ expect: run
//@ std: c++20
//@ args: -w
//@ skip(gcc): g++ rejects the nested braces around a scalar
//@ xfail(kiln): WP-6441, the template loses a brace pair and binds the reference to q
int k;
struct G { const int *const &r; };
template <class T> int f() {
    int *q = nullptr;
    G a{{{q}}};
    q = &k;
    return a.r == nullptr;
}
int main() { return f<int>() ? 0 : 1; }
