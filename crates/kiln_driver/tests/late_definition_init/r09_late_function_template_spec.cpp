template<class T> constexpr int ft(T);
template<> constexpr int ft(int);
int v = ft(0);
template<> constexpr int ft(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
