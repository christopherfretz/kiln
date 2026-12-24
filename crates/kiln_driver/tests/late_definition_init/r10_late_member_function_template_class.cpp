template<class T> struct S{ constexpr int g() const; };
int v = S<int>{}.g();
template<class T> constexpr int S<T>::g() const { return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
