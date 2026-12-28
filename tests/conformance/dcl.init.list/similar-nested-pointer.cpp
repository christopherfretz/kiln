//@ expect: run
//@ std: c++20
//@ args: -w
//@ skip(gcc): g++ rejects the nested braces around a scalar
int k;
int h(const int *const &r, int *&q) { q = &k; return r == nullptr; }
template <class T> int f() {
    int *q = nullptr;
    auto p = &h;
    return p({{q}}, q);
}
int main() { return f<int>() ? 0 : 1; }
