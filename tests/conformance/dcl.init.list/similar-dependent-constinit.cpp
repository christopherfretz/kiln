//@ expect: run
//@ std: c++20
//@ args: -w
int k;
int *g;
template <class T> int f() {
    constinit static const T *const &r = {g};
    g = &k;
    return r == nullptr;
}
int main() { return f<int>(); }
