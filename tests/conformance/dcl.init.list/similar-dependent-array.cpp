//@ expect: run
//@ std: c++20
//@ args: -w
template <class T> int f() {
    int q[2] = {0, 5};
    const T (&r)[2] = {q};
    return r[1] != 5;
}
int main() { return f<int>(); }
