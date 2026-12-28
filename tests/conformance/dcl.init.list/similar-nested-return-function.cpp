//@ expect: run
//@ std: c++20
//@ args: -w
//@ skip(gcc): g++ rejects the nested braces around a scalar
int k;
template <class T> const int *const &rr(int *&q) { return {{q}}; }
template <class T> int f() {
    int *q = nullptr;
    // Compare addresses only. The returned temporary has expired.
    const void *a = &rr<T>(q);
    return a != &q;
}
int main() { return f<int>() ? 0 : 1; }
