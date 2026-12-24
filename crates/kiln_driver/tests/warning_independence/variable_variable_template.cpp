// args: -std=c++20
// expect: fact k dynamic
int run() { return 7; }
extern const int v;
template <class T> const T m = T(v + 1);
int h() { return m<int> + 1; }
extern const int v = 4;
int k = __builtin_constant_p(m<int>) ? 6 : run();
int main() { return k; }
