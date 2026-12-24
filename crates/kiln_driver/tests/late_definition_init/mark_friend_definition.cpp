// `f` is defined by the friend declaration in `W<int>`, which `w` instantiates after the first use of `v<int>`.
constexpr int f(int);
template <class T> int v = f(T());
int first = v<int>;
template <class T> struct W { friend constexpr int f(T) { return 5; } };
W<int> w;
int main() { return v<int>; }
