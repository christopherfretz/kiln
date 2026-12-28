//@ expect: run
//@ std: c++20
//@ args: -w
int k;
template <class T> int f() {
    int *q = nullptr;
    const T *const volatile &r = {q};
    q = &k;
    return r == nullptr;
}
int main() { return f<int>(); }
