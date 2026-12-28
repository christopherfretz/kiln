template<class T> constexpr int ft(T);
int v = ft(0);
template<class T> constexpr int ft(T){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
