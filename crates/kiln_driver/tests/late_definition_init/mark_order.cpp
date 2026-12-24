// g++ takes the first point of instantiation and starts `v<int>`.
constexpr int f(int);
template <class T> int v = f(T());
int first = v<int>;
constexpr int f(int) { return 5; }
int main() { return v<int>; }
