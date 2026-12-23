struct A{ int x; constexpr A():x(1){} constexpr ~A(); };
template<class T> struct X{ static A m; static inline A n; static const inline A o; }; template<class T> A X<T>::m;
template<class T> A vt;
int use=X<int>::m.x+X<int>::n.x+X<int>::o.x+vt<int>.x;
constexpr A::~A(){}
int main() { return use; }
